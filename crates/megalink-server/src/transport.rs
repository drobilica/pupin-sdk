use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, atomic::AtomicBool};
use std::time::{Duration, Instant};

pub trait Connection: Read + Write + AsRawFd + Send {}

impl<T: Read + Write + AsRawFd + Send> Connection for T {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Local,
    View,
    Control,
}

pub struct Accepted {
    pub stream: Box<dyn Connection>,
    pub access: Access,
    pub enabled: Option<Arc<AtomicBool>>,
}

pub trait Listener: AsRawFd {
    fn accept(&self) -> io::Result<Option<Accepted>>;
    fn keep_alive(&self, _now: Instant) -> bool {
        false
    }
    fn deadline(&self, _now: Instant) -> Option<Instant> {
        None
    }
}

fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED fills a ucred of the size we pass on a socket we own.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut len,
        )
    };
    (result == 0).then_some(cred.uid)
}

impl Listener for UnixListener {
    fn accept(&self) -> io::Result<Option<Accepted>> {
        loop {
            let (stream, _) = self.accept()?;
            // SAFETY: getuid has no preconditions.
            let uid = unsafe { libc::getuid() };
            if peer_uid(&stream).is_some_and(|peer| peer == 0 || peer == uid)
                && stream.set_nonblocking(true).is_ok()
            {
                return Ok(Some(Accepted {
                    stream: Box::new(stream),
                    access: Access::Local,
                    enabled: None,
                }));
            }
        }
    }
}

pub struct LocalTcp {
    listener: TcpListener,
    token: Option<[u8; 32]>,
}

impl LocalTcp {
    pub fn bind(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            token: None,
        })
    }

    pub fn authenticate(mut self, token: [u8; 32]) -> Self {
        self.token = Some(token);
        self
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

impl AsRawFd for LocalTcp {
    fn as_raw_fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }
}

impl Listener for LocalTcp {
    fn accept(&self) -> io::Result<Option<Accepted>> {
        let (mut stream, _) = self.listener.accept()?;
        if let Some(token) = &self.token
            && !local_token(&mut stream, token)
        {
            return Ok(None);
        }
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        Ok(Some(Accepted {
            stream: Box::new(stream),
            access: Access::Local,
            enabled: None,
        }))
    }
}

fn local_token(stream: &mut TcpStream, expected: &[u8; 32]) -> bool {
    let deadline = Instant::now() + Duration::from_millis(150);
    let mut token = [0; 32];
    let mut done = 0;
    while done < token.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return false;
        }
        match stream.read(&mut token[done..]) {
            Ok(0) => return false,
            Ok(n) => done += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    let _ = stream.set_read_timeout(None);
    expected
        .iter()
        .zip(token)
        .fold(0, |acc, (a, b)| acc | (a ^ b))
        == 0
}

pub struct Ble {
    listener: megalink_ble::Listener<Access>,
}

impl Ble {
    pub fn bind(peer: &str, access: Access) -> io::Result<Self> {
        Self::bind_peers(&[(peer, access)])
    }

    pub fn bind_peers(grants: &[(&str, Access)]) -> io::Result<Self> {
        if grants.iter().any(|(_, access)| *access == Access::Local) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self {
            listener: megalink_ble::Listener::bind_peers(grants.iter().copied())?,
        })
    }
}

impl AsRawFd for Ble {
    fn as_raw_fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }
}

impl Listener for Ble {
    fn accept(&self) -> io::Result<Option<Accepted>> {
        let (stream, &access) = self.listener.accept_peer()?;
        Ok(Some(Accepted {
            stream: Box::new(stream),
            access,
            enabled: None,
        }))
    }
}
