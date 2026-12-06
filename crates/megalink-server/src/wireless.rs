//! Admission and local pairing administration for authenticated Wi-Fi clients.

use crate::{Accepted, Access, Listener};
use megalink_secure::store::{Store, key_text, parse_key};
use megalink_secure::{
    Greeting, Handshake, Identity, Pairing, Peer, PublicKey, Role, SecureStream,
};
use pupin_engine::{Ringer, Wake, access::peer_uid};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const HANDSHAKES: usize = 4;

struct Admin {
    store: Store,
    local_pairing: fn() -> bool,
    peers: Vec<Peer>,
    pairing: Pairing,
    sessions: Vec<Active>,
}

struct Active {
    peer: PublicKey,
    socket: TcpStream,
    connected: Arc<AtomicBool>,
}

impl Admin {
    fn authorize(&self, key: &PublicKey) -> Option<Role> {
        self.peers
            .iter()
            .find(|peer| peer.key == *key)
            .map(|peer| peer.role)
    }

    fn commit(&mut self, id: u64, peer: Peer) -> io::Result<()> {
        if !(self.local_pairing)() || self.pairing.active(Instant::now()) != Some(id) {
            return Err(closed());
        }
        let key = peer.key;
        let mut peers = self.peers.clone();
        peers.retain(|other| other.key != key);
        peers.push(peer);
        self.store.save_peers(&peers)?;
        self.pairing.take(id, Instant::now());
        self.peers = peers;
        self.disconnect(key);
        Ok(())
    }

    fn revoke(&mut self, key: PublicKey) -> io::Result<()> {
        let mut peers = self.peers.clone();
        peers.retain(|peer| peer.key != key);
        self.store.save_peers(&peers)?;
        self.peers = peers;
        self.disconnect(key);
        Ok(())
    }

    fn disconnect(&mut self, key: PublicKey) {
        self.sessions.retain(|session| {
            if session.peer == key {
                session.connected.store(false, Ordering::Release);
                let _ = session.socket.shutdown(Shutdown::Both);
                false
            } else {
                session.connected.load(Ordering::Relaxed)
            }
        });
    }

    fn attach(
        &mut self,
        peer: PublicKey,
        role: Role,
        stream: SecureStream,
    ) -> io::Result<Accepted> {
        if self.authorize(&peer) != Some(role) {
            return Err(closed());
        }
        self.sessions
            .retain(|session| session.connected.load(Ordering::Relaxed));
        if self.sessions.len() >= HANDSHAKES {
            return Err(closed());
        }
        let connected = Arc::new(AtomicBool::new(true));
        self.sessions.push(Active {
            peer,
            socket: stream.socket().try_clone()?,
            connected: connected.clone(),
        });
        let access = match role {
            Role::View => Access::View,
            Role::Control => Access::Control,
        };
        Ok(Accepted {
            stream: Box::new(Session {
                stream,
                connected: connected.clone(),
            }),
            access,
            enabled: Some(connected),
        })
    }
}

struct Session {
    stream: SecureStream,
    connected: Arc<AtomicBool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.connected.store(false, Ordering::Relaxed);
        let _ = self.stream.socket().shutdown(Shutdown::Both);
    }
}

impl AsRawFd for Session {
    fn as_raw_fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }
}

impl Read for Session {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.stream.read(output)
    }
}

impl Write for Session {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

pub struct Wireless {
    accepted: mpsc::Receiver<Accepted>,
    wake: Wake,
    stop: Ringer,
    thread: Option<std::thread::JoinHandle<()>>,
    admin: Arc<Mutex<Admin>>,
    workers: Arc<AtomicUsize>,
}

impl Wireless {
    pub fn start(
        network: TcpListener,
        local: UnixListener,
        directory: PathBuf,
        device_uid: u32,
        local_pairing: fn() -> bool,
    ) -> io::Result<Self> {
        network.set_nonblocking(true)?;
        local.set_nonblocking(true)?;
        let store = Store::open(directory)?;
        let identity = Arc::new(store.identity()?);
        let admin = Arc::new(Mutex::new(Admin {
            peers: store.peers()?,
            store,
            local_pairing,
            pairing: Pairing::default(),
            sessions: Vec::new(),
        }));
        let wake = Wake::new()?;
        let stop = Wake::new()?;
        let stop_signal = stop.ringer()?;
        let (tx, accepted) = mpsc::sync_channel(HANDSHAKES);
        let workers = Arc::new(AtomicUsize::new(0));
        let broker = Broker {
            tx,
            wake: Arc::new(wake.ringer()?),
            identity,
            admin: admin.clone(),
            workers: workers.clone(),
            device_uid,
        };
        let thread = std::thread::Builder::new()
            .name("megalink-wifi".into())
            .spawn(move || broker.run(network, local, stop))?;
        Ok(Self {
            accepted,
            wake,
            stop: stop_signal,
            thread: Some(thread),
            admin,
            workers,
        })
    }
}

impl Drop for Wireless {
    fn drop(&mut self) {
        self.stop.ring();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl AsRawFd for Wireless {
    fn as_raw_fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }
}

impl Listener for Wireless {
    fn accept(&self) -> io::Result<Option<Accepted>> {
        self.wake.drain();
        Ok(self.accepted.try_recv().ok())
    }

    fn keep_alive(&self, now: Instant) -> bool {
        self.workers.load(Ordering::Acquire) > 0 || self.deadline(now).is_some()
    }

    fn deadline(&self, now: Instant) -> Option<Instant> {
        self.admin
            .lock()
            .ok()?
            .pairing
            .deadline()
            .filter(|deadline| *deadline > now)
    }
}

struct Broker {
    tx: mpsc::SyncSender<Accepted>,
    wake: Arc<Ringer>,
    identity: Arc<Identity>,
    admin: Arc<Mutex<Admin>>,
    workers: Arc<AtomicUsize>,
    device_uid: u32,
}

struct Worker(Arc<AtomicUsize>, Arc<Ringer>);

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
        self.1.ring();
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "access refused")
}

impl Broker {
    fn run(self, network: TcpListener, local: UnixListener, stop: Wake) {
        loop {
            let mut fds = [
                libc::pollfd {
                    fd: network.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: local.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: stop.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // SAFETY: polling a live slice of our own descriptors.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            if fds[2].revents != 0 {
                return;
            }
            if fds[1].revents & libc::POLLIN != 0
                && let Ok((stream, _)) = local.accept()
                && peer_uid(&stream).is_some_and(|uid| uid == 0 || uid == self.device_uid)
            {
                let _ = self.local_command(stream);
                self.wake.ring();
            }
            if fds[0].revents & libc::POLLIN != 0 {
                for _ in 0..HANDSHAKES {
                    let Ok((stream, _)) = network.accept() else {
                        break;
                    };
                    self.handshake(stream);
                }
            }
        }
    }

    fn handshake(&self, stream: TcpStream) {
        let workers = self.workers.load(Ordering::Acquire);
        if workers >= HANDSHAKES {
            return;
        }
        self.workers.fetch_add(1, Ordering::AcqRel);
        let worker = Worker(self.workers.clone(), self.wake.clone());
        self.wake.ring();
        let admin = self.admin.clone();
        let identity = self.identity.clone();
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let _ = std::thread::Builder::new()
            .name("megalink-handshake".into())
            .spawn(move || {
                let _worker = worker;
                if let Ok(Some(client)) = admit(stream, &identity, &admin)
                    && tx.try_send(client).is_ok()
                {
                    wake.ring();
                }
            });
    }

    fn local_command(&self, mut stream: UnixStream) -> io::Result<()> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_millis(250)))?;
        stream.set_write_timeout(Some(Duration::from_millis(250)))?;
        let mut request = String::new();
        BufReader::new((&stream).take(128)).read_line(&mut request)?;
        let result = {
            let mut admin = self.admin.lock().map_err(|_| closed())?;
            admin_command(&mut admin, request.trim_end())
        };
        match result {
            Ok(reply) => stream.write_all(reply.as_bytes()),
            Err(err) => writeln!(stream, "error {err}"),
        }
    }
}

fn admit(
    socket: TcpStream,
    identity: &Identity,
    admin: &Mutex<Admin>,
) -> io::Result<Option<Accepted>> {
    let (handshake, greeting) = Handshake::accept(socket)?;
    match greeting {
        Greeting::Pair => {
            handshake.pair(
                identity,
                || {
                    let mut admin = admin.lock().ok()?;
                    (admin.local_pairing)()
                        .then(|| admin.pairing.ticket(Instant::now()))
                        .flatten()
                },
                |id, peer| admin.lock().map_err(|_| closed())?.commit(id, peer),
            )?;
            Ok(None)
        }
        Greeting::Connect => {
            let (stream, peer, role) =
                handshake.connect(identity, |key| admin.lock().ok()?.authorize(key))?;
            stream.set_nonblocking(true)?;
            keepalive(stream.as_raw_fd())?;
            admin
                .lock()
                .map_err(|_| closed())?
                .attach(peer, role, stream)
                .map(Some)
        }
    }
}

fn admin_command(admin: &mut Admin, request: &str) -> io::Result<String> {
    let (operation, arg) = request.split_once(' ').unwrap_or((request, ""));
    match operation {
        "list" if arg.is_empty() => {
            let mut response = String::from("ok\n");
            for peer in &admin.peers {
                response.push_str(&format!(
                    "{} {} {}\n",
                    key_text(&peer.key),
                    peer.role.name(),
                    peer.name
                ));
            }
            Ok(response)
        }
        "pair" if (admin.local_pairing)() => {
            let role = Role::parse(arg).ok_or_else(closed)?;
            let opened = admin.pairing.begin(role)?;
            Ok(format!("ok {} {}\n", opened.id, opened.code.as_str()))
        }
        "pending" => {
            let id = arg.parse().map_err(io::Error::other)?;
            let status = if admin.pairing.exhausted(id, Instant::now()) {
                "exhausted"
            } else if admin.pairing.active(Instant::now()) == Some(id) {
                "pending"
            } else {
                "closed"
            };
            Ok(format!("ok {status}\n"))
        }
        "cancel" => {
            let id = arg.parse().map_err(io::Error::other)?;
            admin.pairing.take(id, Instant::now());
            Ok("ok\n".into())
        }
        "revoke" => {
            admin.revoke(parse_key(arg).ok_or_else(closed)?)?;
            Ok("ok\n".into())
        }
        _ => Err(closed()),
    }
}

fn keepalive(fd: RawFd) -> io::Result<()> {
    for (level, option, value) in [
        (libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1),
        (libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 30),
        (libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 30),
        (libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 2),
    ] {
        // SAFETY: the socket is alive and the option is a C integer.
        if unsafe {
            libc::setsockopt(
                fd,
                level,
                option,
                (&raw const value).cast(),
                std::mem::size_of_val(&value) as _,
            )
        } < 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
