//! A blocking connection to one engine: call it, watch its events.

use megalink_proto::{Body, EngineCall, EngineEvent, EngineWatch, Envelope, FailureCode, Reader};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const SOCKET_DIR: &str = "/run/pupin/engine";

pub fn socket_path(engine: &str) -> PathBuf {
    let directory = std::env::var_os("PUPIN_ENGINE_DIR").map(PathBuf::from).unwrap_or_else(|| SOCKET_DIR.into());
    socket_in(&directory, engine)
}

pub fn socket_in(dir: &Path, engine: &str) -> PathBuf {
    dir.join(format!("{engine}.sock"))
}

/// The engines served in `dir`, sorted: one socket each.
pub fn engines_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".sock").map(String::from))
        .collect();
    names.sort();
    names
}

#[derive(Debug)]
pub enum CallError {
    Io(io::Error),
    Refused(FailureCode, String),
    NoAnswer,
    Protocol(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Io(e) => write!(f, "{e}"),
            CallError::Refused(code, msg) if msg.is_empty() => write!(f, "{code:?}"),
            CallError::Refused(code, msg) => write!(f, "{code:?}: {msg}"),
            CallError::NoAnswer => write!(f, "no answer from the engine"),
            CallError::Protocol(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CallError {}

impl From<io::Error> for CallError {
    fn from(e: io::Error) -> Self {
        CallError::Io(e)
    }
}

pub struct Client {
    stream: UnixStream,
    reader: Reader,
    next_id: u32,
    events: VecDeque<EngineEvent>,
}

impl Client {
    pub fn connect(engine: &str) -> io::Result<Client> {
        Client::at(&socket_path(engine))
    }

    pub fn at(path: &Path) -> io::Result<Client> {
        Ok(Client { stream: UnixStream::connect(path)?, reader: Reader::new(), next_id: 0, events: VecDeque::new() })
    }

    /// Calls the engine and returns its reply; events that arrive meanwhile are kept for
    /// [`Client::next_event`].
    pub fn call(&mut self, engine: &str, data: Vec<u8>, control: bool, timeout: Duration) -> Result<Vec<u8>, CallError> {
        match self.ask(Body::EngineCall(EngineCall { engine: engine.into(), data, control }), timeout)? {
            Body::EngineReply(r) => Ok(r.data),
            other => Err(unexpected(other)),
        }
    }

    pub fn watch(&mut self, engine: &str, timeout: Duration) -> Result<(), CallError> {
        match self.ask(Body::EngineWatch(EngineWatch { engine: engine.into() }), timeout)? {
            Body::Done(_) => Ok(()),
            other => Err(unexpected(other)),
        }
    }

    /// The next event from a watched engine, or None after `timeout`.
    pub fn next_event(&mut self, timeout: Duration) -> Result<Option<EngineEvent>, CallError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(e) = self.events.pop_front() {
                return Ok(Some(e));
            }
            while let Some(m) = self.next_message()? {
                if let (0, Some(Body::EngineEvent(e))) = (m.id, m.body) {
                    self.events.push_back(e);
                }
            }
            if self.events.is_empty() && !self.receive(deadline)? {
                return Ok(None);
            }
        }
    }

    /// The events that already arrived, also those kept during a call, without waiting: for a
    /// UI that polls [`Client`]'s fd in its own loop. Events sent just before the engine closed
    /// the connection still come; the error follows on the next call.
    pub fn events_now(&mut self) -> Result<Vec<EngineEvent>, CallError> {
        self.stream.set_nonblocking(true)?;
        let read = self.read_available();
        self.stream.set_nonblocking(false)?;
        while let Some(m) = self.next_message()? {
            if let (0, Some(Body::EngineEvent(e))) = (m.id, m.body) {
                self.events.push_back(e);
            }
        }
        if self.events.is_empty() {
            read?;
        }
        Ok(self.events.drain(..).collect())
    }

    pub(super) fn take_queued_events(&mut self) -> impl Iterator<Item = EngineEvent> + '_ {
        self.events.drain(..)
    }

    fn read_available(&mut self) -> Result<(), CallError> {
        let mut buf = [0u8; 16384];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => return Err(CallError::Protocol("the engine closed the connection".into())),
                Ok(n) => self.reader.push(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn ask(&mut self, body: Body, timeout: Duration) -> Result<Body, CallError> {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        let bytes = Envelope::new(id, body).to_wire().map_err(|e| CallError::Protocol(e.to_string()))?;
        self.stream.write_all(&bytes)?;
        let deadline = Instant::now() + timeout;
        loop {
            while let Some(m) = self.next_message()? {
                match m.body {
                    Some(Body::EngineEvent(e)) if m.id == 0 => self.events.push_back(e),
                    Some(Body::Failure(f)) if m.id == id => return Err(CallError::Refused(FailureCode::try_from(f.code).unwrap_or(FailureCode::Unknown), f.message)),
                    Some(b) if m.id == id => return Ok(b),
                    _ => {}
                }
            }
            if !self.receive(deadline)? {
                return Err(CallError::NoAnswer);
            }
        }
    }

    fn next_message(&mut self) -> Result<Option<Envelope>, CallError> {
        self.reader.next_message().map_err(|e| CallError::Protocol(e.to_string()))
    }

    /// Reads whatever bytes arrive before `deadline` into the reader; false when none did.
    fn receive(&mut self, deadline: Instant) -> Result<bool, CallError> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        self.stream.set_read_timeout(Some(left))?;
        let mut buf = [0u8; 16384];
        match self.stream.read(&mut buf) {
            Ok(0) => Err(CallError::Protocol("the engine closed the connection".into())),
            Ok(n) => {
                self.reader.push(&buf[..n]);
                Ok(true)
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}

impl AsRawFd for Client {
    fn as_raw_fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }
}

fn unexpected(body: Body) -> CallError {
    CallError::Protocol(format!("unexpected answer {body:?}"))
}
