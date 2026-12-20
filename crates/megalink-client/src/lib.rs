//! megaLink client connection, request framing and ADB tunnel lifetime.

use megalink_proto::*;
use megalink_secure::store::Store;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::ops::ControlFlow;
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
pub mod local;

const SOCKET: &str = "/run/megalink/megalink.sock";

pub struct Link {
    stream: Transport,
    reader: Reader,
    next: u32,
    welcome: Welcome,
    forward: Option<(Option<String>, u16)>,
}

enum Transport {
    #[cfg(target_os = "linux")]
    Ble(megalink_ble::Channel),
    Plain(TcpStream),
    Wifi(Box<megalink_secure::SecureStream>),
}

impl Transport {
    fn tcp(&self) -> Option<&TcpStream> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Ble(_) => None,
            Self::Plain(socket) => Some(socket),
            Self::Wifi(stream) => Some(stream.socket()),
        }
    }
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Ble(channel) => channel.read(buf),
            Self::Plain(socket) => socket.read(buf),
            Self::Wifi(stream) => stream.read(buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Ble(channel) => channel.write(buf),
            Self::Plain(socket) => socket.write(buf),
            Self::Wifi(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Ble(channel) => channel.flush(),
            Self::Plain(socket) => socket.flush(),
            Self::Wifi(stream) => stream.flush(),
        }
    }
}

pub type WifiOpenError = WirelessOpenError;

#[derive(Debug)]
pub enum WirelessOpenError {
    Unreachable(String),
    Other(String),
}

impl std::fmt::Display for WirelessOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(message) | Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for WirelessOpenError {}

fn wifi_socket(address: &str) -> Result<TcpStream, WirelessOpenError> {
    let addresses: Vec<_> = address
        .to_socket_addrs()
        .map_err(|error| WirelessOpenError::Other(format!("{address}: {error}")))?
        .take(4)
        .collect();
    let mut last = None;
    for socket in addresses {
        match TcpStream::connect_timeout(&socket, Duration::from_secs(3)) {
            Ok(socket) => return Ok(socket),
            Err(error) => last = Some(error),
        }
    }
    Err(match last {
        Some(error) => WirelessOpenError::Unreachable(format!("{address}: {error}")),
        None => WirelessOpenError::Other(format!("{address}: no address")),
    })
}

pub fn pair_wifi(address: &str, code: &str, name: &str) -> Result<(), String> {
    let store = Store::client().map_err(|e| e.to_string())?;
    pair_wifi_in(&store, address, code, name)
}

pub fn pair_wifi_in(store: &Store, address: &str, code: &str, name: &str) -> Result<(), String> {
    let identity = store.identity().map_err(|e| e.to_string())?;
    megalink_secure::pair_client(
        wifi_socket(address).map_err(|e| e.to_string())?,
        &identity,
        code,
        name,
        |pin| store.save_pin(address, &pin),
    )
    .map_err(|e| e.to_string())
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some(socket) = self.stream.tcp() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        if let Some((serial, port)) = self.forward.take() {
            let _ = adb(&serial)
                .args(["forward", "--remove", &format!("tcp:{port}")])
                .output();
        }
    }
}

fn adb(serial: &Option<String>) -> Command {
    let mut c = Command::new("adb");
    if let Some(s) = serial {
        c.args(["-s", s]);
    }
    c
}

impl Link {
    pub fn open(
        serial: Option<String>,
        connect: Option<String>,
        client: &str,
    ) -> Result<Link, String> {
        let (addr, forward) = match connect {
            Some(a) => (a, None),
            None => {
                let out = adb(&serial)
                    .args(["forward", "tcp:0", &format!("localfilesystem:{SOCKET}")])
                    .output()
                    .map_err(|e| format!("adb: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "adb forward: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                let port: u16 = String::from_utf8_lossy(&out.stdout)
                    .trim()
                    .parse()
                    .map_err(|_| "adb forward gave no port".to_string())?;
                (format!("127.0.0.1:{port}"), Some((serial, port)))
            }
        };
        let mut stream = match TcpStream::connect(&addr) {
            Ok(s) => s,
            Err(e) => {
                if let Some((serial, port)) = &forward {
                    let _ = adb(serial)
                        .args(["forward", "--remove", &format!("tcp:{port}")])
                        .output();
                }
                return Err(format!("{addr}: {e}"));
            }
        };
        stream.set_nodelay(true).ok();
        #[cfg(target_os = "linux")]
        if forward.is_none()
            && let Some(token) = local::read_token(stream.peer_addr().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?
        {
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .map_err(|e| e.to_string())?;
            stream.write_all(&token).map_err(|e| e.to_string())?;
        }

        Self::hello(Transport::Plain(stream), forward, client).map_err(|e| e.to_string())
    }

    pub fn open_ble(address: &str, client: &str) -> Result<Self, String> {
        for attempt in 0..3 {
            match Self::open_ble_checked(address, client) {
                Err(WirelessOpenError::Unreachable(_)) if attempt < 2 => {
                    std::thread::sleep(Duration::from_millis(500));
                }
                result => return result.map_err(|e| e.to_string()),
            }
        }
        unreachable!()
    }

    pub fn open_ble_checked(address: &str, client: &str) -> Result<Self, WirelessOpenError> {
        #[cfg(target_os = "linux")]
        {
            let channel = megalink_ble::Channel::connect(address).map_err(|e| {
                let why = format!("BLE {address}: {e}");
                match e.kind() {
                    std::io::ErrorKind::InvalidInput
                    | std::io::ErrorKind::PermissionDenied
                    | std::io::ErrorKind::Unsupported => WirelessOpenError::Other(why),
                    _ => WirelessOpenError::Unreachable(why),
                }
            })?;
            Self::hello(Transport::Ble(channel), None, client)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (address, client);
            Err(WirelessOpenError::Other("BLE requires Linux".into()))
        }
    }

    pub fn open_wifi(address: &str, client: &str) -> Result<Self, String> {
        Self::open_wifi_checked(address, client).map_err(|error| error.to_string())
    }

    pub fn open_wifi_in(store: &Store, address: &str, client: &str) -> Result<Self, String> {
        Self::open_paired_wifi(store, address, client).map_err(|error| error.to_string())
    }

    pub fn open_wifi_checked(address: &str, client: &str) -> Result<Self, WirelessOpenError> {
        let store = Store::client().map_err(|error| WirelessOpenError::Other(error.to_string()))?;
        Self::open_paired_wifi(&store, address, client)
    }

    fn open_paired_wifi(
        store: &Store,
        address: &str,
        client: &str,
    ) -> Result<Self, WirelessOpenError> {
        let peer = store
            .pin(address)
            .map_err(|error| WirelessOpenError::Other(error.to_string()))?
            .ok_or_else(|| {
                WirelessOpenError::Other("pair this address first with megalink --pair".into())
            })?;
        let identity = store
            .identity()
            .map_err(|error| WirelessOpenError::Other(error.to_string()))?;
        let stream = megalink_secure::connect_client(wifi_socket(address)?, &identity, &peer)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
                    WirelessOpenError::Unreachable(error.to_string())
                }
                _ => WirelessOpenError::Other(error.to_string()),
            })?;
        Self::hello(Transport::Wifi(Box::new(stream)), None, client)
    }

    fn hello(
        stream: Transport,
        forward: Option<(Option<String>, u16)>,
        client: &str,
    ) -> Result<Self, WirelessOpenError> {
        let mut link = Self {
            stream,
            reader: Reader::new(),
            next: 0,
            welcome: Welcome::default(),
            forward,
        };
        let response = link.ask(
            Body::Hello(Hello {
                version: VERSION,
                caps: 0,
                client: client.into(),
            }),
            Duration::from_secs(5),
        );
        match response.map_err(|error| {
            #[cfg(target_os = "linux")]
            if matches!(link.stream, Transport::Ble(_))
                && (error == "no answer from the device"
                    || error == "the device closed the connection"
                    || error.starts_with("send: ")
                    || error.starts_with("receive: "))
            {
                return WirelessOpenError::Unreachable(error);
            }
            WirelessOpenError::Other(error)
        })? {
            Body::Welcome(welcome) => {
                link.welcome = welcome;
                Ok(link)
            }
            other => Err(WirelessOpenError::Other(format!(
                "no welcome: {}",
                describe(&other)
            ))),
        }
    }

    pub fn frame_timeout(&self) -> Duration {
        #[cfg(target_os = "linux")]
        if matches!(self.stream, Transport::Ble(_)) {
            return Duration::from_secs(20);
        }
        Duration::from_secs(5)
    }

    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    pub fn send(&mut self, body: Body) -> Result<u32, String> {
        self.next = self.next.wrapping_add(1).max(1);
        let bytes = Envelope::new(self.next, body)
            .to_wire()
            .map_err(|e| e.to_string())?;
        if let Some(socket) = self.stream.tcp() {
            socket
                .set_write_timeout(Some(Duration::from_secs(5)))
                .map_err(|e| e.to_string())?;
        }
        self.stream
            .write_all(&bytes)
            .and_then(|()| self.stream.flush())
            .map_err(|e| format!("send: {e}"))?;
        Ok(self.next)
    }

    pub fn receive(&mut self, timeout: Duration) -> Result<Option<Envelope>, String> {
        self.read_wire(Instant::now() + timeout)
    }

    fn read_wire(&mut self, deadline: Instant) -> Result<Option<Envelope>, String> {
        let mut buf = [0u8; 65536];
        loop {
            if let Some(message) = self.reader.next_message().map_err(|e| e.to_string())? {
                return Ok(Some(message));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            if let Some(socket) = self.stream.tcp() {
                socket
                    .set_read_timeout(Some(left))
                    .map_err(|e| e.to_string())?;
            }
            #[cfg(target_os = "linux")]
            if let Transport::Ble(ble) = &self.stream {
                ble.read_timeout(left).map_err(|e| e.to_string())?;
            }
            match self.stream.read(&mut buf) {
                Ok(0) => return Err("the device closed the connection".into()),
                Ok(count) => self.reader.push(&buf[..count]),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("receive: {e}")),
            }
        }
    }

    pub fn ask(&mut self, body: Body, timeout: Duration) -> Result<Body, String> {
        let id = self.send(body)?;
        let deadline = Instant::now() + timeout;
        while let Some(message) = self.read_wire(deadline)? {
            if message.id == id {
                return message.body.ok_or_else(|| "empty reply".into());
            }
        }
        Err("no answer from the device".into())
    }

    pub fn done(&mut self, body: Body, timeout: Duration) -> Result<(), String> {
        match self.ask(body, timeout)? {
            Body::Done(_) => Ok(()),
            other => Err(describe(&other)),
        }
    }

    pub fn engine_events(
        &mut self,
        deadline: Instant,
        mut seen: impl FnMut(EngineEvent) -> ControlFlow<()>,
    ) -> Result<(), String> {
        while let Some(message) =
            self.receive(deadline.saturating_duration_since(Instant::now()))?
        {
            if let (0, Some(Body::EngineEvent(event))) = (message.id, message.body)
                && seen(event).is_break()
            {
                break;
            }
        }
        Ok(())
    }

    pub fn key(&mut self, name: &str, action: KeyAction) -> Result<(), String> {
        self.done(
            Body::Key(Key {
                name: name.into(),
                action: action as i32,
            }),
            Duration::from_secs(5),
        )
    }
}

pub fn describe(b: &Body) -> String {
    match b {
        Body::Failure(f) => {
            let code = FailureCode::try_from(f.code)
                .map(|c| format!("{c:?}"))
                .unwrap_or_else(|_| f.code.to_string());
            if f.message.is_empty() {
                code
            } else {
                format!("{code}: {}", f.message)
            }
        }
        other => format!("unexpected {other:?}"),
    }
}
