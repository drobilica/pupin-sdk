use prost::{Enumeration, Message, Oneof};

pub const VERSION: u32 = 1;

pub const CAP_MIRROR: u64 = 1;
pub const CAP_KEYS: u64 = 1 << 1;
pub const CAP_TEXT: u64 = 1 << 2;
pub const CAP_APPS: u64 = 1 << 3;
pub const CAP_ENGINES: u64 = 1 << 4;

pub const MAX_MESSAGE: usize = 1 << 20;

#[derive(Clone, PartialEq, Message)]
pub struct Envelope {
    #[prost(uint32, tag = "1")]
    pub id: u32,
    #[prost(
        oneof = "Body",
        tags = "10, 11, 12, 13, 20, 30, 31, 40, 41, 50, 51, 60, 61, 62, 63, 70, 71, 72, 73, 80, 81, 82, 83, 84, 85"
    )]
    pub body: Option<Body>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Body {
    #[prost(message, tag = "10")]
    Hello(Hello),
    #[prost(message, tag = "11")]
    Welcome(Welcome),
    #[prost(message, tag = "12")]
    Done(Done),
    #[prost(message, tag = "13")]
    Failure(Failure),
    #[prost(message, tag = "20")]
    Key(Key),
    #[prost(message, tag = "30")]
    FramePull(FramePull),
    #[prost(message, tag = "31")]
    Frame(FrameUpdate),
    #[prost(message, tag = "40")]
    TextPull(TextPull),
    #[prost(message, tag = "41")]
    Text(Text),
    #[prost(message, tag = "50")]
    Settle(Settle),
    #[prost(message, tag = "51")]
    Until(Until),
    #[prost(message, tag = "60")]
    AppsPull(AppsPull),
    #[prost(message, tag = "61")]
    Apps(Apps),
    #[prost(message, tag = "62")]
    AppStart(AppStart),
    #[prost(message, tag = "63")]
    AppStop(AppStop),
    #[prost(message, tag = "70")]
    StatePull(StatePull),
    #[prost(message, tag = "71")]
    State(State),
    #[prost(message, tag = "72")]
    Mirror(Mirror),
    #[prost(message, tag = "73")]
    Wake(Wake),
    #[prost(message, tag = "80")]
    EngineCall(EngineCall),
    #[prost(message, tag = "81")]
    EngineReply(EngineReply),
    #[prost(message, tag = "82")]
    EngineWatch(EngineWatch),
    #[prost(message, tag = "83")]
    EngineEvent(EngineEvent),
    #[prost(message, tag = "84")]
    EnginesPull(EnginesPull),
    #[prost(message, tag = "85")]
    Engines(Engines),
}

#[derive(Clone, PartialEq, Message)]
pub struct Hello {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(uint64, tag = "2")]
    pub caps: u64,
    #[prost(string, tag = "3")]
    pub client: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
#[repr(i32)]
pub enum SessionAccess {
    Unreported = 0,
    Local = 1,
    View = 2,
    Control = 3,
}

impl SessionAccess {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unreported => "unreported",
            Self::Local => "local",
            Self::View => "view only",
            Self::Control => "control",
        }
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Welcome {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    /// Protocol features supported by the server. See access for this session's permission.
    #[prost(uint64, tag = "2")]
    pub caps: u64,
    #[prost(uint32, tag = "3")]
    pub width: u32,
    #[prost(uint32, tag = "4")]
    pub height: u32,
    #[prost(string, tag = "5")]
    pub device: String,
    /// Permission assigned by the server for this session.
    #[prost(enumeration = "SessionAccess", tag = "6")]
    pub access: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Done {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
#[repr(i32)]
pub enum FailureCode {
    Unknown = 0,
    Unsupported = 1,
    BadRequest = 2,
    Timeout = 3,
    Busy = 4,
    NotFound = 5,
    Denied = 6,
}

#[derive(Clone, PartialEq, Message)]
pub struct Failure {
    #[prost(enumeration = "FailureCode", tag = "1")]
    pub code: i32,
    #[prost(string, tag = "2")]
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
#[repr(i32)]
pub enum KeyAction {
    Tap = 0,
    Down = 1,
    Up = 2,
}

#[derive(Clone, PartialEq, Message)]
pub struct Key {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(enumeration = "KeyAction", tag = "2")]
    pub action: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct FramePull {
    #[prost(bool, tag = "1")]
    pub full: bool,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct RowRun {
    #[prost(uint32, tag = "1")]
    pub y: u32,
    #[prost(uint32, tag = "2")]
    pub n: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct FrameUpdate {
    #[prost(uint64, tag = "1")]
    pub seq: u64,
    #[prost(bool, tag = "2")]
    pub keyframe: bool,
    #[prost(message, repeated, tag = "3")]
    pub runs: Vec<RowRun>,
    #[prost(bytes = "vec", tag = "4")]
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct TextPull {}

#[derive(Clone, PartialEq, Message)]
pub struct Text {
    #[prost(bool, tag = "1")]
    pub available: bool,
    #[prost(uint64, tag = "2")]
    pub seq: u64,
    #[prost(string, tag = "3")]
    pub text: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Settle {
    #[prost(uint32, tag = "1")]
    pub quiet_ms: u32,
    #[prost(uint32, tag = "2")]
    pub timeout_ms: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Until {
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(uint32, tag = "2")]
    pub timeout_ms: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppsPull {}

#[derive(Clone, PartialEq, Message)]
pub struct App {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(bool, tag = "3")]
    pub running: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Apps {
    #[prost(message, repeated, tag = "1")]
    pub apps: Vec<App>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppStart {
    #[prost(string, tag = "1")]
    pub id: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct AppStop {}

#[derive(Clone, PartialEq, Message)]
pub struct StatePull {}

#[derive(Clone, PartialEq, Message)]
pub struct State {
    #[prost(string, tag = "1")]
    pub foreground: String,
    #[prost(bool, tag = "2")]
    pub screen_on: bool,
    #[prost(bool, tag = "3")]
    pub locked: bool,
    #[prost(bool, tag = "4")]
    pub mirror: bool,
}

/// A call to an engine; `data` is the engine's own message from its API. `control` asks to
/// be the engine's controlling client, which calls that change something need.
#[derive(Clone, PartialEq, Message)]
pub struct EngineCall {
    #[prost(string, tag = "1")]
    pub engine: String,
    #[prost(bytes = "vec", tag = "2")]
    pub data: Vec<u8>,
    #[prost(bool, tag = "3")]
    pub control: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct EngineReply {
    #[prost(bytes = "vec", tag = "1")]
    pub data: Vec<u8>,
}

/// Asks for the engine's events; they arrive as `EngineEvent` with id 0.
#[derive(Clone, PartialEq, Message)]
pub struct EngineWatch {
    #[prost(string, tag = "1")]
    pub engine: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct EngineEvent {
    #[prost(string, tag = "1")]
    pub engine: String,
    #[prost(bytes = "vec", tag = "2")]
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct EnginesPull {}

#[derive(Clone, PartialEq, Message)]
pub struct Engines {
    #[prost(string, repeated, tag = "1")]
    pub names: Vec<String>,
}

/// Turns the screen on and restarts its idle timer, as a key press would, without the key.
#[derive(Clone, PartialEq, Message)]
pub struct Wake {}

#[derive(Clone, PartialEq, Message)]
pub struct Mirror {
    #[prost(bool, tag = "1")]
    pub on: bool,
}

#[derive(Debug)]
pub enum ProtoError {
    TooLarge(usize),
    Decode(prost::DecodeError),
    Frame(&'static str),
}

impl std::fmt::Display for ProtoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProtoError::TooLarge(n) => write!(f, "message of {n} bytes exceeds {MAX_MESSAGE}"),
            ProtoError::Decode(e) => write!(f, "decode: {e}"),
            ProtoError::Frame(s) => write!(f, "frame: {s}"),
        }
    }
}

impl std::error::Error for ProtoError {}

impl From<prost::DecodeError> for ProtoError {
    fn from(e: prost::DecodeError) -> Self {
        ProtoError::Decode(e)
    }
}

impl Envelope {
    pub fn new(id: u32, body: Body) -> Self {
        Envelope {
            id,
            body: Some(body),
        }
    }

    pub fn to_wire(&self) -> Result<Vec<u8>, ProtoError> {
        let len = self.encoded_len();
        if len > MAX_MESSAGE {
            return Err(ProtoError::TooLarge(len));
        }
        let mut b = Vec::with_capacity(4 + len);
        b.extend_from_slice(&(len as u32).to_le_bytes());
        self.encode(&mut b).expect("Vec grows as needed");
        Ok(b)
    }
}

/// Splits a byte stream into messages. After `TooLarge` the stream is unusable: the reader
/// stays failed and drops further input, and the connection should be closed.
#[derive(Default)]
pub struct Reader {
    buf: Vec<u8>,
    start: usize,
    failed: Option<usize>,
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, data: &[u8]) {
        if self.failed.is_some() {
            return;
        }
        if self.start > 0 {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        self.buf.extend_from_slice(data);
    }

    pub fn next_message(&mut self) -> Result<Option<Envelope>, ProtoError> {
        if let Some(len) = self.failed {
            return Err(ProtoError::TooLarge(len));
        }
        let avail = &self.buf[self.start..];
        if avail.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_le_bytes(avail[..4].try_into().unwrap()) as usize;
        if len > MAX_MESSAGE {
            self.failed = Some(len);
            self.buf = Vec::new();
            self.start = 0;
            return Err(ProtoError::TooLarge(len));
        }
        if avail.len() < 4 + len {
            return Ok(None);
        }
        let env = Envelope::decode(&avail[4..4 + len]);
        self.start += 4 + len;
        Ok(Some(env?))
    }
}
