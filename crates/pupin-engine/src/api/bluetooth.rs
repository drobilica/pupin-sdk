//! The `bluetooth` engine's API: the radio, devices nearby and paired, pairing with its code
//! prompts, connecting and forgetting, and watching for item trackers.

use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "bluetooth";
pub const WATCH_SECS: u32 = 60;
pub const WATCH_MAX_SECS: u32 = 900;
/// The text form's limit: `megalink` waits 60 s for a job to end.
const TEXT_WATCH_MAX_SECS: u32 = 50;
const TEXT_WATCH_SECS: u32 = 30;

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    #[prost(message, tag = "1")]
    Get(Get),
    #[prost(message, tag = "2")]
    Scan(Scan),
    #[prost(message, tag = "3")]
    StopScan(StopScan),
    #[prost(message, tag = "4")]
    SetRadio(SetRadio),
    #[prost(message, tag = "5")]
    Pair(Pair),
    /// Answers the open prompt.
    #[prost(message, tag = "6")]
    Answer(Answer),
    #[prost(message, tag = "7")]
    Connect(Connect),
    #[prost(message, tag = "8")]
    Disconnect(Disconnect),
    #[prost(message, tag = "9")]
    Forget(Forget),
    /// Forgets every paired device.
    #[prost(message, tag = "10")]
    Reset(Reset),
    #[prost(message, tag = "11")]
    Watch(Watch),
    #[prost(message, tag = "12")]
    TrackerSound(TrackerSound),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

/// Looks for devices for `seconds` (0 is 10; at most 60).
#[derive(Clone, PartialEq, Message)]
pub struct Scan {
    #[prost(uint32, tag = "1")]
    pub seconds: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct StopScan {}

#[derive(Clone, PartialEq, Message)]
pub struct SetRadio {
    #[prost(bool, tag = "1")]
    pub on: bool,
}

/// Pairs, trusts and connects. `confirm` and `code` answer the prompt ahead, for scripts.
#[derive(Clone, PartialEq, Message)]
pub struct Pair {
    #[prost(string, tag = "1")]
    pub address: String,
    #[prost(bool, tag = "2")]
    pub confirm: bool,
    #[prost(string, optional, tag = "3")]
    pub code: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Answer {
    #[prost(bool, tag = "1")]
    pub accept: bool,
    /// For the Enter prompts.
    #[prost(string, tag = "2")]
    pub code: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Connect {
    #[prost(string, tag = "1")]
    pub address: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Disconnect {
    #[prost(string, tag = "1")]
    pub address: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Forget {
    #[prost(string, tag = "1")]
    pub address: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Reset {}

#[derive(Clone, PartialEq, Message)]
pub struct TrackerSound {
    #[prost(string, tag = "1")]
    pub address: String,
}

/// Listens for item trackers for `seconds` (0: [`WATCH_SECS`], at most [`WATCH_MAX_SECS`]),
/// following each through its address changes and judging which stay with you. A Watch while
/// one runs extends it, never shortens it, and keeps what it heard. `StopScan` ends it.
#[derive(Clone, PartialEq, Message)]
pub struct Watch {
    #[prost(uint32, tag = "1")]
    pub seconds: u32,
    /// A device address or a tracker id whose every signal reading comes as a [`Signal`].
    #[prost(string, tag = "2")]
    pub locate: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Job {
    None = 0,
    Reading = 1,
    Scanning = 2,
    TurningOn = 3,
    TurningOff = 4,
    Pairing = 5,
    Connecting = 6,
    Disconnecting = 7,
    Forgetting = 8,
    Resetting = 9,
    Watching = 10,
    TrackerSound = 11,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum TrackerKind {
    None = 0,
    AirTag = 1,
    /// Another tag on Apple's Find My network.
    FindMy = 2,
    /// AirPods, on Find My; not a tag.
    AirPods = 3,
    /// Another Apple device on Find My; not a tag.
    AppleDevice = 4,
    SmartTag = 5,
    Tile = 6,
    Chipolo = 7,
    /// A tag on Google's Find Hub network.
    FindHub = 8,
}

impl TrackerKind {
    pub fn label(self) -> &'static str {
        match self {
            TrackerKind::None => "",
            TrackerKind::AirTag => "AirTag",
            TrackerKind::FindMy => "Find My tag",
            TrackerKind::AirPods => "AirPods",
            TrackerKind::AppleDevice => "Apple device",
            TrackerKind::SmartTag => "Galaxy SmartTag",
            TrackerKind::Tile => "Tile",
            TrackerKind::Chipolo => "Chipolo",
            TrackerKind::FindHub => "Find Hub tag",
        }
    }

    /// Made to be carried with something: the kinds that can be warned about.
    pub fn is_tag(self) -> bool {
        !matches!(self, TrackerKind::None | TrackerKind::AirPods | TrackerKind::AppleDevice)
    }
}

/// An item tracker a watch heard.
#[derive(Clone, PartialEq, Message)]
pub struct Tracker {
    /// The first address it was heard on; it stays when the tracker changes address.
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub address: String,
    #[prost(enumeration = "TrackerKind", tag = "3")]
    pub kind: i32,
    /// It says it is away from its owner; unknown for most kinds.
    #[prost(bool, optional, tag = "4")]
    pub separated: Option<bool>,
    #[prost(string, tag = "5")]
    pub name: String,
    /// Smoothed.
    #[prost(sint32, tag = "6")]
    pub rssi: i32,
    /// Seconds since it was first heard.
    #[prost(uint32, tag = "7")]
    pub heard_s: u32,
    /// How long it has stayed with you, once that is judged (10 minutes); else 0.
    #[prost(uint32, tag = "8")]
    pub with_you_s: u32,
    /// A tag that stays with you and is away from its owner, or does not say.
    #[prost(bool, tag = "9")]
    pub warn: bool,
}

/// A signal reading of the device a watch locates.
#[derive(Clone, PartialEq, Message)]
pub struct Signal {
    /// The tracker id, or the address for a device that is not a tracker.
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub address: String,
    #[prost(sint32, tag = "3")]
    pub rssi: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum PromptKind {
    /// Type `code` on the other device; nothing to answer.
    Show = 0,
    /// Is `code` the same on both? Answer accept or not.
    Confirm = 1,
    /// Type the other device's PIN here.
    EnterPin = 2,
    /// Type the other device's six-digit passkey here.
    EnterPasskey = 3,
}

#[derive(Clone, PartialEq, Message)]
pub struct Prompt {
    #[prost(string, tag = "1")]
    pub address: String,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(enumeration = "PromptKind", tag = "3")]
    pub kind: i32,
    #[prost(string, tag = "4")]
    pub code: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Device {
    #[prost(string, tag = "1")]
    pub address: String,
    /// Empty when the device has not said its name.
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(bool, tag = "3")]
    pub paired: bool,
    #[prost(bool, tag = "4")]
    pub connected: bool,
    #[prost(bool, tag = "5")]
    pub trusted: bool,
    #[prost(sint32, optional, tag = "6")]
    pub rssi: Option<i32>,
    /// BlueZ's icon name, e.g. "audio-headset" or "input-keyboard".
    #[prost(string, tag = "7")]
    pub icon: String,
    #[prost(uint32, tag = "8")]
    pub class: u32,
    #[prost(uint32, tag = "9")]
    pub appearance: u32,
    #[prost(bool, tag = "10")]
    pub random_address: bool,
    /// Bluetooth SIG company ids from its manufacturer data.
    #[prost(uint32, repeated, tag = "11")]
    pub manufacturers: Vec<u32>,
    #[prost(enumeration = "TrackerKind", tag = "12")]
    pub tracker: i32,
    /// For trackers that say whether they are away from their owner.
    #[prost(bool, optional, tag = "13")]
    pub separated: Option<bool>,
}

/// Every reply, and the state event.
#[derive(Clone, PartialEq, Message)]
pub struct State {
    /// An adapter and BlueZ are there.
    #[prost(bool, tag = "1")]
    pub present: bool,
    #[prost(bool, tag = "2")]
    pub radio: bool,
    #[prost(string, tag = "3")]
    pub address: String,
    #[prost(string, tag = "4")]
    pub name: String,
    #[prost(bool, tag = "5")]
    pub scanning: bool,
    #[prost(enumeration = "Job", tag = "6")]
    pub job: i32,
    #[prost(string, tag = "7")]
    pub job_address: String,
    #[prost(message, optional, tag = "8")]
    pub prompt: Option<Prompt>,
    /// Paired first, then by signal.
    #[prost(message, repeated, tag = "9")]
    pub devices: Vec<Device>,
    /// Seconds until a watch ends; 0 when none runs.
    #[prost(uint32, tag = "10")]
    pub watch_secs_left: u32,
    /// What the watch heard, those to warn about first, then by signal.
    #[prost(message, repeated, tag = "11")]
    pub trackers: Vec<Tracker>,
    #[prost(bool, tag = "12")]
    pub tracker_sound_supported: bool,
    #[prost(string, tag = "13")]
    pub tracker_sound_address: String,
}

/// A job finished; an empty `error` is success.
#[derive(Clone, PartialEq, Message)]
pub struct Done {
    #[prost(enumeration = "Job", tag = "1")]
    pub job: i32,
    #[prost(string, tag = "2")]
    pub address: String,
    #[prost(string, tag = "3")]
    pub error: String,
    /// A watch's trackers when it ended.
    #[prost(message, repeated, tag = "4")]
    pub trackers: Vec<Tracker>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Event {
    #[prost(oneof = "Happened", tags = "1, 2, 3, 4")]
    pub happened: Option<Happened>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Happened {
    #[prost(message, tag = "1")]
    State(State),
    #[prost(message, tag = "2")]
    Done(Done),
    /// A watch heard a tracker for the first time, or it is now one to warn about.
    #[prost(message, tag = "3")]
    Tracker(Tracker),
    #[prost(message, tag = "4")]
    Signal(Signal),
}

pub fn call(op: Op) -> Vec<u8> {
    Call { op: Some(op) }.encode_to_vec()
}

pub fn decode(call: &[u8]) -> Option<Op> {
    Call::decode(call).ok()?.op
}

pub fn needs_control(call: &[u8]) -> bool {
    !matches!(decode(call), Some(Op::Get(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

fn job_name(job: Job) -> &'static str {
    match job {
        Job::None => "idle",
        Job::Reading => "reading",
        Job::Scanning => "scanning",
        Job::TurningOn => "turning on",
        Job::TurningOff => "turning off",
        Job::Pairing => "pairing",
        Job::Connecting => "connecting",
        Job::Disconnecting => "disconnecting",
        Job::Forgetting => "forgetting",
        Job::Resetting => "resetting",
        Job::Watching => "watching",
        Job::TrackerSound => "tracker sound",
    }
}

fn span(secs: u32) -> String {
    if secs < 120 { format!("{secs} s") } else { format!("{} min", secs / 60) }
}

/// One line: `!` first for a tracker to warn about.
pub fn describe_tracker(t: &Tracker) -> String {
    format!("{} {}", if t.warn { "!" } else { " " }, tracker_words(t))
}

fn tracker_words(t: &Tracker) -> String {
    let mut head = vec![t.kind().label().to_string()];
    if !t.name.is_empty() {
        head.push(format!("\"{}\"", t.name));
    }
    head.extend([t.address.clone(), format!("{} dBm", t.rssi)]);
    let mut tail = Vec::new();
    if t.separated == Some(true) {
        tail.push("separated".to_string());
    }
    tail.push(if t.with_you_s > 0 { format!("with you {}", span(t.with_you_s)) } else { format!("heard {}", span(t.heard_s)) });
    format!("{} {}", head.join(" "), tail.join(", "))
}

fn prompt_text(p: &Prompt) -> String {
    let who = if p.name.is_empty() { &p.address } else { &p.name };
    match p.kind() {
        PromptKind::Show => format!("type {} on {who}", p.code),
        PromptKind::Confirm => format!("{who} shows {}? answer yes or no", p.code),
        PromptKind::EnterPin => format!("{who} asks for its PIN: answer CODE"),
        PromptKind::EnterPasskey => format!("{who} asks for its passkey: answer CODE"),
    }
}

fn describe(s: &State) -> String {
    if !s.present {
        return if s.job() == Job::None { "no Bluetooth".into() } else { format!("{}…", job_name(s.job())) };
    }
    let mut head = vec![format!("radio {}", if s.radio { "on" } else { "off" }), format!("{} {}", s.name, s.address)];
    if s.scanning {
        head.push("scanning".into());
    }
    if s.watch_secs_left > 0 {
        head.push(format!("watching {} s more", s.watch_secs_left));
    }
    if s.job() != Job::None {
        head.push(format!("{} {}", job_name(s.job()), s.job_address).trim_end().to_string());
    }
    let mut lines = vec![head.join(", ")];
    lines.extend(s.prompt.as_ref().map(prompt_text));
    for d in &s.devices {
        let mut tags: Vec<String> = Vec::new();
        if d.paired {
            tags.push("paired".into());
        }
        tags.extend(d.rssi.map(|r| format!("{r} dBm")));
        let name = if d.name.is_empty() { "?" } else { &d.name };
        lines.push(format!("{} {} {} {}", if d.connected { "*" } else { " " }, d.address, name, tags.join(" ")).trim_end().to_string());
    }
    if !s.trackers.is_empty() {
        lines.push("trackers:".into());
        lines.extend(s.trackers.iter().map(describe_tracker));
    }
    lines.join("\n")
}

/// The job a call starts and the device it is about; none for calls done in their reply.
fn job_of(op: &Op) -> Option<(Job, &str)> {
    Some(match op {
        Op::Get(_) => (Job::Reading, ""),
        Op::Scan(_) => (Job::Scanning, ""),
        Op::SetRadio(r) => (if r.on { Job::TurningOn } else { Job::TurningOff }, ""),
        Op::Pair(p) => (Job::Pairing, p.address.as_str()),
        Op::Connect(c) => (Job::Connecting, c.address.as_str()),
        Op::Disconnect(d) => (Job::Disconnecting, d.address.as_str()),
        Op::Forget(f) => (Job::Forgetting, f.address.as_str()),
        Op::Reset(_) => (Job::Resetting, ""),
        Op::Watch(_) => (Job::Watching, ""),
        Op::TrackerSound(t) => (Job::TrackerSound, t.address.as_str()),
        Op::StopScan(_) | Op::Answer(_) => return None,
    })
}

fn done_text(d: &Done) -> Result<String, String> {
    let what = format!("{} {}", job_name(d.job()), d.address);
    if !d.error.is_empty() {
        return Err(format!("{} failed: {}", what.trim_end(), d.error));
    }
    let mut lines = vec![format!("{} done", what.trim_end())];
    if d.job() == Job::Watching && d.trackers.is_empty() {
        lines.push("no trackers heard".into());
    }
    lines.extend(d.trackers.iter().map(describe_tracker));
    Ok(lines.join("\n"))
}

fn watch(seconds: Option<&str>, locate: String) -> Result<Op, String> {
    let seconds = match seconds {
        None => TEXT_WATCH_SECS,
        Some(s) => s.parse().ok().filter(|n| (1..=TEXT_WATCH_MAX_SECS).contains(n)).ok_or_else(|| format!("not seconds from 1 to {TEXT_WATCH_MAX_SECS}: {s}"))?,
    };
    Ok(Op::Watch(Watch { seconds, locate }))
}

pub struct Text;

impl super::TextApi for Text {
    fn engine(&self) -> &'static str {
        NAME
    }

    fn parse(&self, words: &str) -> Result<Vec<u8>, String> {
        let address = |a: &str| a.to_ascii_uppercase();
        let op = match words.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["get"] => Op::Get(Get {}),
            ["scan"] => Op::Scan(Scan { seconds: 0 }),
            ["scan", s] => Op::Scan(Scan { seconds: s.parse().map_err(|_| format!("not a number: {s}"))? }),
            ["stop"] => Op::StopScan(StopScan {}),
            ["radio", "on"] => Op::SetRadio(SetRadio { on: true }),
            ["radio", "off"] => Op::SetRadio(SetRadio { on: false }),
            ["pair", a] => Op::Pair(Pair { address: address(a), confirm: false, code: None }),
            ["pair", a, "yes"] => Op::Pair(Pair { address: address(a), confirm: true, code: None }),
            ["pair", a, code] => Op::Pair(Pair { address: address(a), confirm: false, code: Some(code.to_string()) }),
            ["answer", "yes"] => Op::Answer(Answer { accept: true, code: String::new() }),
            ["answer", "no"] => Op::Answer(Answer { accept: false, code: String::new() }),
            ["answer", code] => Op::Answer(Answer { accept: true, code: code.to_string() }),
            ["connect", a] => Op::Connect(Connect { address: address(a) }),
            ["disconnect", a] => Op::Disconnect(Disconnect { address: address(a) }),
            ["forget", a] => Op::Forget(Forget { address: address(a) }),
            ["reset"] => Op::Reset(Reset {}),
            ["trackers"] => watch(None, String::new())?,
            ["trackers", s] => watch(Some(s), String::new())?,
            ["locate", a] => watch(None, address(a))?,
            ["locate", a, s] => watch(Some(s), address(a))?,
            _ => return Err(format!("bluetooth: {}", self.usage())),
        };
        Ok(call(op))
    }

    fn needs_control(&self, call: &[u8]) -> bool {
        needs_control(call)
    }

    fn reply(&self, data: &[u8]) -> String {
        match State::decode(data) {
            Ok(s) => describe(&s),
            Err(e) => format!("undecodable reply: {e}"),
        }
    }

    fn event(&self, data: &[u8]) -> String {
        match Event::decode(data).map(|e| e.happened) {
            Ok(Some(Happened::State(s))) => describe(&s),
            Ok(Some(Happened::Done(d))) => done_text(&d).unwrap_or_else(|e| e),
            Ok(Some(Happened::Tracker(t))) => format!("{} {}", if t.warn { "warning: tracker" } else { "tracker" }, tracker_words(&t)),
            Ok(Some(Happened::Signal(s))) => format!("signal {} {} dBm", s.address, s.rssi),
            Ok(None) => "empty event".into(),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn pending(&self, call: &[u8], reply: &[u8]) -> bool {
        let Some(op) = decode(call) else { return false };
        let Ok(s) = State::decode(reply) else { return false };
        match op {
            Op::Scan(_) => s.scanning,
            Op::Watch(_) => (1..=TEXT_WATCH_MAX_SECS).contains(&s.watch_secs_left),
            op => job_of(&op).is_some() && s.job() != Job::None,
        }
    }

    /// The Done of the job the call started; for a read, any Done.
    fn finished(&self, call: &[u8], event: &[u8]) -> Option<Result<String, String>> {
        let op = decode(call)?;
        let (job, address) = job_of(&op)?;
        let Happened::Done(d) = Event::decode(event).ok()?.happened? else { return None };
        (job == Job::Reading || (d.job() == job && d.address == address)).then(|| done_text(&d))
    }

    fn usage(&self) -> &'static str {
        "get | scan [SECONDS] | stop | radio on|off | pair MAC [yes|CODE] | answer yes|no|CODE | connect MAC | disconnect MAC | forget MAC | reset | trackers [SECONDS] | locate MAC [SECONDS]"
    }
}
