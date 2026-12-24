//! The loop an engine process runs: one socket per engine, one poll() over sockets, clients
//! and the engines' own fds. Nothing runs between events.

use crate::access::{self, Allowed, DEVICE_UID};
use crate::engine::{Engine, Refusal};
use crate::wake::Wake;
use megalink_proto::{Body, Done, EngineEvent, EngineReply, Engines, Envelope, Failure, FailureCode, Reader};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

const CONTROL_IDLE: Duration = Duration::from_secs(30);
const MAX_CLIENTS_PER_ENGINE: usize = 8;
const MAX_OUT: usize = 1 << 20;
const READ_CAP: usize = 64 << 10;

/// One engine and the socket it is served on.
struct Served {
    listener: UnixListener,
    engine: Box<dyn Engine>,
    controller: Option<Controller>,
    watchers: usize,
}

impl Served {
    /// Its own fds and deadline matter only while someone watches or a job runs.
    fn awake(&self) -> bool {
        self.watchers > 0 || self.engine.busy()
    }
}

#[derive(Clone, Copy)]
struct Controller {
    token: u64,
    last_call: Instant,
}

struct Conn {
    token: u64,
    served: usize,
    stream: UnixStream,
    reader: Reader,
    out: Vec<u8>,
    from_device_ui: bool,
    watching: bool,
    dead: bool,
}

impl Conn {
    fn send(&mut self, id: u32, body: Body) {
        match Envelope::new(id, body).to_wire() {
            Ok(bytes) => self.out.extend_from_slice(&bytes),
            Err(e) if id != 0 => return self.send(id, failure(FailureCode::Unknown, format!("reply not sent: {e}"))),
            Err(_) => {}
        }
        self.flush();
    }

    fn flush(&mut self) {
        while !self.out.is_empty() {
            match self.stream.write(&self.out) {
                Ok(0) => return self.dead = true,
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return self.dead = true,
            }
        }
        if self.out.len() > MAX_OUT {
            self.dead = true;
        }
    }

    fn read_requests(&mut self) -> Vec<Envelope> {
        let mut chunk = [0u8; 16384];
        let mut taken = 0;
        while taken < READ_CAP {
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    self.dead = true;
                    break;
                }
                Ok(n) => {
                    self.reader.push(&chunk[..n]);
                    taken += n;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    self.dead = true;
                    break;
                }
            }
        }
        let mut requests = Vec::new();
        loop {
            match self.reader.next_message() {
                Ok(Some(m)) => requests.push(m),
                Ok(None) => break,
                Err(_) => {
                    self.dead = true;
                    break;
                }
            }
        }
        requests
    }
}

fn failure(code: FailureCode, message: impl Into<String>) -> Body {
    Body::Failure(Failure { code: code as i32, message: message.into() })
}

/// Serves engines until it has been idle for the grace time (when started by systemd) or
/// forever.
pub struct Host {
    served: Vec<Served>,
    conns: Vec<Conn>,
    next_token: u64,
    allowed: Allowed,
    device_uid: u32,
    control_idle: Duration,
    idle_grace: Option<Duration>,
    idle_since: Instant,
    stop: Option<Wake>,
}

static STOP_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn ring_stop(_signal: libc::c_int) {
    let one = 1u64.to_ne_bytes();
    // SAFETY: write(2) on an eventfd is async-signal-safe; the fd is never closed.
    unsafe { libc::write(STOP_FD.load(Ordering::Relaxed), one.as_ptr().cast(), 8) };
}

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    pub fn new() -> Host {
        Host {
            served: Vec::new(),
            conns: Vec::new(),
            next_token: 0,
            allowed: Allowed::look_up(),
            device_uid: DEVICE_UID,
            control_idle: CONTROL_IDLE,
            idle_grace: None,
            idle_since: Instant::now(),
            stop: None,
        }
    }

    /// Return from [`run`](Host::run) on SIGTERM or SIGINT, so the engines are dropped and park
    /// their hardware. For one host per process.
    pub fn stop_on_signals(&mut self) -> io::Result<()> {
        let wake = Wake::new()?;
        STOP_FD.store(wake.ringer()?.leak(), Ordering::Relaxed);
        for signal in [libc::SIGTERM, libc::SIGINT] {
            // SAFETY: installs a handler that only writes to an eventfd.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = ring_stop as *const () as libc::sighandler_t;
                action.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut action.sa_mask);
                if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
        }
        self.stop = Some(wake);
        Ok(())
    }

    pub fn stop_on_wake(&mut self, wake: Wake) {
        self.stop = Some(wake);
    }

    /// The user whose control always wins (the device UI); [`DEVICE_UID`] unless changed.
    pub fn set_device_uid(&mut self, uid: u32) {
        self.device_uid = uid;
    }

    /// How long control stays with a client that stopped making calls; 30 s unless changed.
    pub fn set_control_idle(&mut self, idle: Duration) {
        self.control_idle = idle;
    }

    /// Exit after `grace` with no clients and no busy engine (socket activation starts the
    /// host again on the next connection).
    pub fn exit_when_idle(&mut self, grace: Duration) {
        self.idle_grace = Some(grace);
    }

    /// Serves `engine` on `listener`; calls must name this engine.
    pub fn serve(&mut self, listener: UnixListener, engine: Box<dyn Engine>) -> io::Result<()> {
        listener.set_nonblocking(true)?;
        self.served.push(Served { listener, engine, controller: None, watchers: 0 });
        Ok(())
    }

    pub fn run(&mut self) -> io::Result<()> {
        loop {
            let now = Instant::now();
            if self.idle_enough(now) {
                return Ok(());
            }
            let was_kept = self.kept();
            let woken = self.wait(now)?;
            if self.stop.as_ref().is_some_and(Wake::drain) {
                return Ok(());
            }
            let now = Instant::now();
            self.accept();
            self.serve_requests(now);
            self.run_engines(&woken, now);
            self.drop_dead();
            if was_kept && !self.kept() {
                self.idle_since = now;
            }
        }
    }

    fn any_busy(&self) -> bool {
        self.served.iter().any(|s| s.engine.busy())
    }

    /// A client or a running job keeps the host from exiting.
    fn kept(&self) -> bool {
        !self.conns.is_empty() || self.any_busy()
    }

    /// The moment the host may exit, while nothing keeps it.
    fn idle_deadline(&self) -> Option<Instant> {
        let grace = self.idle_grace?;
        (!self.kept()).then(|| self.idle_since + grace)
    }

    fn idle_enough(&self, now: Instant) -> bool {
        self.idle_deadline().is_some_and(|at| now >= at)
    }

    /// Sleeps until something happens; returns which engines' own fds became readable.
    fn wait(&mut self, now: Instant) -> io::Result<Vec<bool>> {
        let mut fds: Vec<libc::pollfd> = Vec::new();
        let mut engine_fds: Vec<std::ops::Range<usize>> = Vec::new();
        let poll_in = |fd: RawFd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        for s in &self.served {
            fds.push(poll_in(s.listener.as_raw_fd()));
            let start = fds.len();
            if s.awake() {
                fds.extend(s.engine.fds().into_iter().map(poll_in));
            }
            engine_fds.push(start..fds.len());
        }
        fds.extend(self.stop.as_ref().map(|w| poll_in(w.as_raw_fd())));
        for c in &self.conns {
            fds.push(libc::pollfd { fd: c.stream.as_raw_fd(), events: libc::POLLIN | if c.out.is_empty() { 0 } else { libc::POLLOUT }, revents: 0 });
        }
        let engine_deadlines = self.served.iter().filter(|s| s.awake()).filter_map(|s| s.engine.deadline());
        let next = engine_deadlines.chain(self.idle_deadline()).min();
        let timeout = next.map_or(-1, |at| at.saturating_duration_since(now).as_millis().min(i32::MAX as u128) as i32 + 1);
        // SAFETY: fds is a live slice of pollfd of the length we pass.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) } < 0 {
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
        Ok(engine_fds.into_iter().map(|r| fds[r].iter().any(|f| f.revents != 0)).collect())
    }

    fn accept(&mut self) {
        for served in 0..self.served.len() {
            while let Ok((stream, _)) = self.served[served].listener.accept() {
                let uid = access::peer_uid(&stream);
                if !uid.is_some_and(|u| self.allowed.contains(u)) || stream.set_nonblocking(true).is_err() {
                    continue;
                }
                self.next_token += 1;
                let mut conn = Conn {
                    token: self.next_token,
                    served,
                    stream,
                    reader: Reader::new(),
                    out: Vec::new(),
                    from_device_ui: uid == Some(self.device_uid),
                    watching: false,
                    dead: false,
                };
                if self.conns.iter().filter(|c| c.served == served).count() >= MAX_CLIENTS_PER_ENGINE {
                    conn.send(0, failure(FailureCode::Busy, "too many clients"));
                    continue;
                }
                self.conns.push(conn);
            }
        }
    }

    fn serve_requests(&mut self, now: Instant) {
        let mut requests = Vec::new();
        for (conn, c) in self.conns.iter_mut().enumerate() {
            c.flush();
            requests.extend(c.read_requests().into_iter().map(|r| (conn, r)));
        }
        for (conn, request) in requests {
            let reply = self.answer(conn, request.body, now);
            self.conns[conn].send(request.id, reply);
        }
    }

    fn answer(&mut self, conn: usize, request: Option<Body>, now: Instant) -> Body {
        let served = self.conns[conn].served;
        let name = self.served[served].engine.name();
        let named = match &request {
            Some(Body::EngineCall(c)) => Some(c.engine.as_str()),
            Some(Body::EngineWatch(w)) => Some(w.engine.as_str()),
            _ => None,
        };
        if named.is_some_and(|n| n != name) {
            return failure(FailureCode::NotFound, format!("this socket serves {name}"));
        }
        match request {
            Some(Body::EngineCall(call)) => self.call(conn, &call.data, call.control, now),
            Some(Body::EngineWatch(_)) => {
                self.start_watching(conn);
                Body::Done(Done {})
            }
            Some(Body::EnginesPull(_)) => Body::Engines(Engines { names: vec![name.to_string()] }),
            _ => failure(FailureCode::Unsupported, "not an engine request"),
        }
    }

    fn call(&mut self, conn: usize, data: &[u8], control: bool, now: Instant) -> Body {
        let served = self.conns[conn].served;
        if self.served[served].engine.requires_device_user(data) && !self.conns[conn].from_device_ui {
            return failure(FailureCode::Unsupported, "this action requires the device user");
        }
        if self.served[served].engine.needs_control(data) && !control {
            return failure(FailureCode::BadRequest, "this call needs control: set the control flag");
        }
        if control && !crate::api::shared_control(self.served[served].engine.name()) && !self.take_control(conn, now) {
            return failure(FailureCode::Busy, "another client controls this engine");
        }
        match self.served[served].engine.handle(data, now) {
            Ok(outcome) => {
                self.broadcast(served, outcome.events);
                Body::EngineReply(EngineReply { data: outcome.reply })
            }
            Err(Refusal { code, message }) => failure(code, message),
        }
    }

    /// The device UI always takes control; others only when nobody else used it recently.
    fn take_control(&mut self, conn: usize, now: Instant) -> bool {
        let caller = &self.conns[conn];
        let served = &self.served[caller.served];
        let free = match served.controller {
            None => true,
            Some(h) if h.token == caller.token => true,
            Some(h) => caller.from_device_ui || now >= h.last_call + self.control_idle || !self.conns.iter().any(|c| c.token == h.token && !c.dead),
        };
        if free {
            self.served[caller.served].controller = Some(Controller { token: caller.token, last_call: now });
        }
        free
    }

    fn start_watching(&mut self, conn: usize) {
        let c = &mut self.conns[conn];
        if c.watching {
            return;
        }
        c.watching = true;
        let served = &mut self.served[c.served];
        served.watchers += 1;
        if served.watchers == 1 {
            served.engine.watched(true);
        }
    }

    fn run_engines(&mut self, woken: &[bool], now: Instant) {
        for served in 0..self.served.len() {
            let s = &self.served[served];
            let due = s.awake() && s.engine.deadline().is_some_and(|d| now >= d);
            if !due && !woken.get(served).copied().unwrap_or(false) {
                continue;
            }
            let events = self.served[served].engine.ready(now);
            self.broadcast(served, events);
        }
    }

    fn broadcast(&mut self, served: usize, events: Vec<Vec<u8>>) {
        let name = self.served[served].engine.name();
        for data in events {
            for c in self.conns.iter_mut().filter(|c| c.served == served && c.watching && !c.dead) {
                c.send(0, Body::EngineEvent(EngineEvent { engine: name.to_string(), data: data.clone() }));
            }
        }
    }

    fn drop_dead(&mut self) {
        for c in self.conns.iter().filter(|c| c.dead && c.watching) {
            let served = &mut self.served[c.served];
            served.watchers -= 1;
            if served.watchers == 0 {
                served.engine.watched(false);
            }
        }
        self.conns.retain(|c| !c.dead);
        for s in &mut self.served {
            if s.controller.is_some_and(|h| !self.conns.iter().any(|c| c.token == h.token)) {
                s.controller = None;
            }
        }
    }
}
