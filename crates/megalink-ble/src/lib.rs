//! Linux LE credit-based channels. The megaLink wire format spans packet boundaries.
#![cfg(target_os = "linux")]

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const SOL_BLUETOOTH: i32 = 274;
const BT_SECURITY: i32 = 4;
const BT_SECURITY_FIPS: u8 = 4;
const BT_SNDMTU: i32 = 12;
const BT_RCVMTU: i32 = 13;
const LE_PUBLIC: u8 = 1;
const MTU: u16 = 1024;
const PSM: u16 = 0x81;

#[repr(C)]
#[derive(Default)]
struct Address {
    family: u16,
    psm: u16,
    mac: [u8; 6],
    cid: u16,
    kind: u8,
    pad: u8,
}

impl Address {
    fn new(mac: [u8; 6], psm: u16) -> Self {
        Self {
            family: libc::AF_BLUETOOTH as u16,
            psm: psm.to_le(),
            mac,
            kind: LE_PUBLIC,
            ..Self::default()
        }
    }
}

fn parse(mac: &str) -> io::Result<[u8; 6]> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a public BLE address AA:BB:CC:DD:EE:FF",
        )
    };
    let mut addr = [0; 6];
    let mut parts = mac.split(':');
    for byte in addr.iter_mut().rev() {
        let part = parts.next().ok_or_else(invalid)?;
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        *byte = u8::from_str_radix(part, 16).map_err(|_| invalid())?;
    }
    if parts.next().is_some() || addr == [0; 6] {
        return Err(invalid());
    }
    Ok(addr)
}

fn needs_connection(info: &str) -> bool {
    let has = |field| info.lines().any(|line| line.trim() == field);
    has("Bonded: yes") && has("Connected: no") && has("Blocked: no")
}

fn prepare_link(peer: &str) {
    let bt = |limit: &str, args: &[&str]| {
        std::process::Command::new("timeout")
            .args(["-k", "1", limit, "bluetoothctl"])
            .args(args)
            .env("LC_ALL", "C")
            .output()
    };
    let Ok(info) = bt("3", &["info", peer]) else {
        return;
    };
    if info.status.success() && needs_connection(&String::from_utf8_lossy(&info.stdout)) {
        let _ = bt("5", &["--timeout", "3", "scan", "le"]);
        let _ = bt("12", &["connect", peer]);
    }
}

fn connection_error(error: io::Error) -> io::Error {
    // BlueZ can report ENOSYS in SO_ERROR after an aborted LE connection.
    if error.raw_os_error() == Some(libc::ENOSYS) {
        io::Error::new(io::ErrorKind::ConnectionAborted, error)
    } else {
        error
    }
}

fn check(n: i32) -> io::Result<()> {
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn option(fd: RawFd, name: i32) -> io::Result<[u8; 2]> {
    let mut bytes = [0u8; 2];
    let mut len = 2;
    // SAFETY: both supported socket options fit the two-byte output buffer.
    check(unsafe {
        libc::getsockopt(fd, SOL_BLUETOOTH, name, bytes.as_mut_ptr().cast(), &mut len)
    })?;
    if len != 2 {
        return Err(io::Error::other("invalid BLE socket option length"));
    }
    Ok(bytes)
}

fn socket(psm: u16) -> io::Result<UnixStream> {
    // SAFETY: socket has no pointer arguments. Protocol zero is L2CAP.
    let fd = unsafe {
        libc::socket(
            libc::AF_BLUETOOTH,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    check(fd)?;
    // SAFETY: fd is a fresh socket. Only generic socket operations are used.
    let stream = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
    let addr = Address::new([0; 6], psm);
    // SAFETY: addr matches Linux sockaddr_l2, including its trailing padding.
    check(unsafe { libc::bind(fd, (&raw const addr).cast(), size_of::<Address>() as _) })?;
    for (name, value) in [
        (BT_SECURITY, [BT_SECURITY_FIPS, 0]),
        (BT_RCVMTU, MTU.to_ne_bytes()),
    ] {
        // SAFETY: both options take two bytes synchronously.
        check(unsafe { libc::setsockopt(fd, SOL_BLUETOOTH, name, value.as_ptr().cast(), 2) })?;
    }
    Ok(stream)
}

pub struct Listener<T = ()> {
    socket: UnixStream,
    peers: std::collections::BTreeMap<[u8; 6], T>,
}

impl<T> AsRawFd for Listener<T> {
    fn as_raw_fd(&self) -> RawFd {
        self.socket.as_raw_fd()
    }
}

impl Listener {
    pub fn bind(peer: &str) -> io::Result<Self> {
        Self::bind_peers([(peer, ())])
    }

    pub fn accept(&self) -> io::Result<Channel> {
        self.accept_peer().map(|(channel, _)| channel)
    }
}

fn peer_map<'a, T>(
    entries: impl IntoIterator<Item = (&'a str, T)>,
) -> io::Result<std::collections::BTreeMap<[u8; 6], T>> {
    let mut peers = std::collections::BTreeMap::new();
    for (peer, value) in entries {
        if peers.insert(parse(peer)?, value).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "duplicate BLE peer",
            ));
        }
    }
    if peers.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no BLE peers"));
    }
    Ok(peers)
}

impl<T> Listener<T> {
    pub fn bind_peers<'a>(entries: impl IntoIterator<Item = (&'a str, T)>) -> io::Result<Self> {
        let peers = peer_map(entries)?;
        let socket = socket(PSM)?;
        // SAFETY: the listening socket is live throughout the call.
        check(unsafe { libc::listen(socket.as_raw_fd(), 4) })?;
        Ok(Self { socket, peers })
    }

    pub fn accept_peer(&self) -> io::Result<(Channel, &T)> {
        let mut addr = Address::default();
        let mut len = size_of::<Address>() as libc::socklen_t;
        // SAFETY: addr and len describe a writable sockaddr_l2.
        let fd = unsafe {
            libc::accept4(
                self.as_raw_fd(),
                (&raw mut addr).cast(),
                &mut len,
                libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            )
        };
        check(fd)?;
        // SAFETY: accept4 returned a new owned descriptor.
        let stream = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
        if len as usize != size_of::<Address>()
            || addr.family != libc::AF_BLUETOOTH as u16
            || addr.kind != LE_PUBLIC
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let grant = self
            .peers
            .get(&addr.mac)
            .ok_or(io::ErrorKind::PermissionDenied)?;
        Ok((Channel::established(stream)?, grant))
    }
}

pub struct Channel {
    io: UnixStream,
    mtu: usize,
    pending: std::io::Cursor<Vec<u8>>,
}

impl AsRawFd for Channel {
    fn as_raw_fd(&self) -> RawFd {
        self.io.as_raw_fd()
    }
}

fn authenticated(security: [u8; 2]) -> bool {
    security[0] >= BT_SECURITY_FIPS && security[1] == 16
}

impl Channel {
    fn established(io: UnixStream) -> io::Result<Self> {
        let security = option(io.as_raw_fd(), BT_SECURITY)?;
        if !authenticated(security) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "authenticated 128-bit BLE bond required",
            ));
        }
        let mtu = u16::from_ne_bytes(option(io.as_raw_fd(), BT_SNDMTU)?);
        if mtu < 23 {
            return Err(io::Error::other("invalid BLE MTU"));
        }
        Ok(Self {
            io,
            mtu: mtu.min(MTU) as usize,
            pending: Default::default(),
        })
    }

    pub fn connect(peer: &str) -> io::Result<Self> {
        let addr = Address::new(parse(peer)?, PSM);
        prepare_link(peer);
        let stream = socket(0)?;
        let fd = stream.as_raw_fd();
        // SAFETY: addr and length describe a valid Linux sockaddr_l2.
        let result =
            unsafe { libc::connect(fd, (&raw const addr).cast(), size_of::<Address>() as _) };
        if let Err(e) = check(result) {
            if e.raw_os_error() != Some(libc::EINPROGRESS) {
                return Err(e);
            }
            let mut p = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            // SAFETY: p holds one valid pollfd for the live socket.
            let n = unsafe { libc::poll(&mut p, 1, 12000) };
            check(n)?;
            if n == 0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if let Some(e) = stream.take_error()? {
                return Err(connection_error(e));
            }
        }
        stream.set_nonblocking(false)?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        Self::established(stream)
    }

    pub fn read_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.io.set_read_timeout(Some(timeout))
    }
}

impl Read for Channel {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pending.position() < self.pending.get_ref().len() as u64 {
            return self.pending.read(buf);
        }
        if buf.len() >= MTU as usize {
            return self.io.read(buf);
        }
        let mut packet = [0; MTU as usize];
        let n = self.io.read(&mut packet)?;
        self.pending = std::io::Cursor::new(packet[..n].to_vec());
        self.pending.read(buf)
    }
}
impl Write for Channel {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.io.write(&buf[..buf.len().min(self.mtu)])
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aborted_le_connection_can_retry() {
        let kind = |code| connection_error(io::Error::from_raw_os_error(code)).kind();
        assert_eq!(kind(libc::ENOSYS), io::ErrorKind::ConnectionAborted);
        assert_eq!(kind(libc::EACCES), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn only_prepare_disconnected_bonds() {
        let peer = "  Bonded: yes\n  Blocked: no\n  Connected: no";
        assert!(needs_connection(peer));
        for field in ["Bonded", "Blocked", "Connected"] {
            assert!(!needs_connection(&peer.replace(field, "Other")));
        }
        assert!(!needs_connection(
            &peer.replace("Connected: no", "Connected: yes")
        ));
    }

    #[test]
    fn require_secure_connections_with_full_key_size() {
        assert!(!authenticated([3, 16]));
        assert!(!authenticated([4, 15]));
        assert!(authenticated([4, 16]));
    }

    #[test]
    fn permissions_follow_the_exact_peer() {
        let a = "AA:BB:CC:DD:EE:FF";
        let b = "11:22:33:44:55:66";
        let peers = peer_map([(a, "view"), (b, "control")]).unwrap();
        assert_eq!(peers[&parse(a).unwrap()], "view");
        assert_eq!(peers[&parse(b).unwrap()], "control");
        assert!(!peers.contains_key(&parse("11:22:33:44:55:67").unwrap()));
        assert!(peer_map([(a, 0), ("aa:bb:cc:dd:ee:ff", 1)]).is_err());
        assert!(peer_map([(a, 0), ("invalid", 1)]).is_err());
        assert!(peer_map::<()>([]).is_err());
    }

    #[test]
    fn addresses_match_linux_l2cap_layout() {
        assert_eq!(size_of::<Address>(), 14);
        assert_eq!(
            parse("01:aB:23:45:67:89").unwrap(),
            [0x89, 0x67, 0x45, 0x23, 0xab, 1]
        );
        for bad in [
            "",
            "AA:BB:CC:DD:EE",
            "00:00:00:00:00:00",
            "AA:BB:CC:DD:EE:FF:00",
            "+1:02:03:04:05:06",
        ] {
            assert!(parse(bad).is_err());
        }
    }

    #[test]
    fn packets_preserve_a_large_frame_and_short_reads() {
        let mut fds = [-1; 2];
        // SAFETY: fds has space for both newly owned descriptors.
        check(unsafe {
            libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, fds.as_mut_ptr())
        })
        .unwrap();
        let [mut tx, mut rx] = fds.map(|fd| Channel {
            // SAFETY: each end of the successful socketpair is owned once.
            io: UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) }),
            mtu: 247,
            pending: Default::default(),
        });
        rx.read_timeout(Duration::from_secs(3)).unwrap();
        tx.io
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let bytes: Vec<_> = (0..108800).map(|v| (v % 251) as u8).collect();
        std::thread::scope(|scope| {
            scope.spawn(|| tx.write_all(&bytes).unwrap());
            let mut received = vec![0; bytes.len()];
            rx.read_exact(&mut received[..3]).unwrap();
            rx.read_exact(&mut received[3..]).unwrap();
            assert_eq!(received, bytes);
        });
    }
}
