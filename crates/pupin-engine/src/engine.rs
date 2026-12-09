use megalink_proto::FailureCode;
use std::os::fd::RawFd;
use std::time::Instant;

/// What a handled call produces: the reply to the caller, and events for everyone watching.
#[derive(Default)]
pub struct Outcome {
    pub reply: Vec<u8>,
    pub events: Vec<Vec<u8>>,
}

impl Outcome {
    pub fn reply(reply: Vec<u8>) -> Outcome {
        Outcome { reply, events: Vec::new() }
    }

    pub fn with_event(mut self, event: Vec<u8>) -> Outcome {
        self.events.push(event);
        self
    }
}

/// A call the engine will not do, with the reason sent back to the caller.
#[derive(Debug)]
pub struct Refusal {
    pub code: FailureCode,
    pub message: String,
}

impl Refusal {
    pub fn new(code: FailureCode, message: impl Into<String>) -> Refusal {
        Refusal { code, message: message.into() }
    }

    pub fn bad_request(message: impl Into<String>) -> Refusal {
        Refusal::new(FailureCode::BadRequest, message)
    }
}

/// One engine. Calls and events are the engine's own protobuf messages, defined in its API
/// module; the host only moves bytes and enforces who may control the engine.
pub trait Engine {
    fn name(&self) -> &'static str;

    /// Whether `call` changes something, so only the controlling client may make it.
    fn needs_control(&self, call: &[u8]) -> bool;

    fn requires_device_user(&self, _call: &[u8]) -> bool {
        false
    }

    fn handle(&mut self, call: &[u8], now: Instant) -> Result<Outcome, Refusal>;

    /// Descriptors the engine waits on (uevents, D-Bus, ...); [`Engine::ready`] runs when one
    /// is readable or the deadline passes. The host only waits on them while someone watches
    /// or the engine is busy.
    fn fds(&self) -> Vec<RawFd> {
        Vec::new()
    }

    /// When [`Engine::ready`] must run next; `ready` has to move or clear it, or the host
    /// would call it again at once.
    fn deadline(&self) -> Option<Instant> {
        None
    }

    /// Someone started watching (true) or the last watcher left (false): a chance to open or
    /// close the sources behind [`Engine::fds`].
    fn watched(&mut self, _anyone: bool) {}

    /// Events caused by the engine's own fds or deadline.
    fn ready(&mut self, _now: Instant) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// A job is running: the host does not exit while this is true.
    fn busy(&self) -> bool {
        false
    }
}
