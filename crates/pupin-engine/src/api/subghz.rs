//! The `subghz` engine's API: scan a band and save what is heard, send a saved signal, and the
//! saved signals. Signals are Flipper `.sub` files, named without the extension.

use super::files::{Answer, Put, Rename};
use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "subghz";
/// The channel a scan listens around when the call gives none: 433.92 MHz.
pub const SCAN_KHZ: u32 = 433_920;
pub const SCAN_SECS: u32 = 30;
pub const SCAN_MAX_SECS: u32 = 600;
/// The most signals a scan lists; it goes on saving new ones past that.
pub const HEARD_MAX: usize = 50;
pub const SEND_MAX_REPEATS: u32 = 20;
/// The CC1101 setups a scan or a send can use.
pub const PRESETS: [&str; 4] = ["AM650", "AM270", "FM238", "FM476"];
/// The transmit powers, in dBm.
pub const TX_POWERS: [i32; 5] = [-10, 0, 5, 7, 10];
pub const REGIONS: [&str; 2] = ["EU", "US"];
/// The text form's limit: `megalink` waits 60 s for a job to end.
const TEXT_SCAN_MAX_SECS: u32 = 50;

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    #[prost(message, tag = "1")]
    Get(Get),
    #[prost(message, tag = "2")]
    Scan(Scan),
    #[prost(message, tag = "3")]
    Send(Send),
    #[prost(message, tag = "4")]
    Stop(Stop),
    #[prost(message, tag = "5")]
    List(List),
    #[prost(message, tag = "6")]
    Show(Show),
    #[prost(message, tag = "7")]
    Delete(Delete),
    #[prost(message, tag = "8")]
    Rename(Rename),
    #[prost(message, tag = "9")]
    Put(Put),
    #[prost(message, tag = "10")]
    Set(Set),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

/// Listens for `secs` (0: [`SCAN_SECS`], at most [`SCAN_MAX_SECS`]) and saves each new signal
/// it decodes at once. A scan with the same settings while one runs extends it.
#[derive(Clone, PartialEq, Message)]
pub struct Scan {
    /// 0: the settings' channel ([`SCAN_KHZ`] until one is set).
    #[prost(uint32, tag = "1")]
    pub khz: u32,
    #[prost(uint32, tag = "2")]
    pub secs: u32,
    /// Only `khz`, instead of hopping the band around it.
    #[prost(bool, tag = "3")]
    pub fixed: bool,
    /// Also save signals nothing decodes, as RAW recordings; always, when the settings say so.
    #[prost(bool, tag = "4")]
    pub keep_raw: bool,
}

/// Sends a saved signal `repeats` times (0: the protocol's own count; at most
/// [`SEND_MAX_REPEATS`]).
#[derive(Clone, PartialEq, Message)]
pub struct Send {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint32, tag = "2")]
    pub repeats: u32,
}

/// Changes the settings scans and sends follow; what the call leaves out stays.
#[derive(Clone, PartialEq, Message)]
pub struct Set {
    /// One of [`REGIONS`].
    #[prost(string, optional, tag = "1")]
    pub region: Option<String>,
    /// Where a scan listens when the call gives no channel.
    #[prost(uint32, optional, tag = "2")]
    pub khz: Option<u32>,
    /// One of [`PRESETS`].
    #[prost(string, optional, tag = "3")]
    pub preset: Option<String>,
    /// One of [`TX_POWERS`].
    #[prost(sint32, optional, tag = "4")]
    pub tx_power: Option<i32>,
    /// Scans keep signals nothing decodes, as RAW recordings.
    #[prost(bool, optional, tag = "5")]
    pub keep_raw: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Settings {
    #[prost(string, tag = "1")]
    pub region: String,
    #[prost(uint32, tag = "2")]
    pub khz: u32,
    #[prost(string, tag = "3")]
    pub preset: String,
    #[prost(sint32, tag = "4")]
    pub tx_power: i32,
    #[prost(bool, tag = "5")]
    pub keep_raw: bool,
}

/// Ends a scan, or a send between repeats.
#[derive(Clone, PartialEq, Message)]
pub struct Stop {}

#[derive(Clone, PartialEq, Message)]
pub struct List {}

/// A saved signal's file.
#[derive(Clone, PartialEq, Message)]
pub struct Show {
    #[prost(string, tag = "1")]
    pub name: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Delete {
    #[prost(string, tag = "1")]
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Job {
    None = 0,
    Scanning = 1,
    Sending = 2,
}

/// A signal a scan heard.
#[derive(Clone, PartialEq, Message)]
pub struct Heard {
    /// The file it is saved in.
    #[prost(string, tag = "1")]
    pub name: String,
    /// e.g. "Princeton", or "RAW".
    #[prost(string, tag = "2")]
    pub proto: String,
    #[prost(string, tag = "3")]
    pub key: String,
    #[prost(uint32, tag = "4")]
    pub khz: u32,
    #[prost(string, tag = "5")]
    pub preset: String,
    #[prost(sint32, optional, tag = "6")]
    pub dbm: Option<i32>,
    /// Saved before this scan; it is not saved again.
    #[prost(bool, tag = "7")]
    pub known: bool,
    /// Times heard in this scan.
    #[prost(uint32, tag = "8")]
    pub count: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct State {
    #[prost(enumeration = "Job", tag = "1")]
    pub job: i32,
    /// Where a scan listens now.
    #[prost(uint32, tag = "2")]
    pub khz: u32,
    #[prost(string, tag = "3")]
    pub preset: String,
    /// A scan hops the band.
    #[prost(bool, tag = "4")]
    pub sweep: bool,
    /// Seconds until the job ends.
    #[prost(uint32, tag = "5")]
    pub secs_left: u32,
    /// The scan's signals, newest first, at most [`HEARD_MAX`].
    #[prost(message, repeated, tag = "6")]
    pub heard: Vec<Heard>,
    /// What is being sent.
    #[prost(string, tag = "7")]
    pub sending: String,
    /// The region whose rules sends follow: "EU" or "US".
    #[prost(string, tag = "8")]
    pub region: String,
    /// Why the radio does not work, when it does not.
    #[prost(string, tag = "9")]
    pub problem: String,
    #[prost(message, optional, tag = "10")]
    pub settings: Option<Settings>,
}

/// Every reply: the state, and what a `List` or `Show` answers.
#[derive(Clone, PartialEq, Message)]
pub struct Reply {
    #[prost(message, optional, tag = "1")]
    pub state: Option<State>,
    #[prost(oneof = "Answer", tags = "2, 3, 4")]
    pub answer: Option<Answer>,
}

/// A job finished; an empty `error` is success. `summary` says what it did.
#[derive(Clone, PartialEq, Message)]
pub struct Done {
    #[prost(enumeration = "Job", tag = "1")]
    pub job: i32,
    #[prost(string, tag = "2")]
    pub error: String,
    #[prost(string, tag = "3")]
    pub summary: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Event {
    #[prost(oneof = "Happened", tags = "1, 2, 3")]
    pub happened: Option<Happened>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Happened {
    #[prost(message, tag = "1")]
    State(State),
    #[prost(message, tag = "2")]
    Done(Done),
    /// A scan heard a signal, new or again.
    #[prost(message, tag = "3")]
    Heard(Heard),
}

pub fn call(op: Op) -> Vec<u8> {
    Call { op: Some(op) }.encode_to_vec()
}

pub fn decode(call: &[u8]) -> Option<Op> {
    Call::decode(call).ok()?.op
}

pub fn needs_control(call: &[u8]) -> bool {
    !matches!(decode(call), Some(Op::Get(_) | Op::List(_) | Op::Show(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

pub fn reply(state: State, answer: Option<Answer>) -> Vec<u8> {
    Reply { state: Some(state), answer }.encode_to_vec()
}

fn mhz(khz: u32) -> String {
    format!("{}.{:02} MHz", khz / 1000, khz % 1000 / 10)
}

pub fn describe_heard(h: &Heard) -> String {
    let mut words = vec![h.proto.clone(), h.key.clone(), mhz(h.khz), h.preset.clone()];
    words.extend(h.dbm.map(|d| format!("{d} dBm")));
    if h.count > 1 {
        words.push(format!("×{}", h.count));
    }
    words.retain(|w| !w.is_empty());
    format!("{}, {}: {}", words.join(" "), if h.known { "known" } else { "new" }, h.name)
}

fn set(what: &str, value: &str) -> Result<Set, String> {
    let mut set = Set::default();
    match what {
        "region" => set.region = Some(value.to_uppercase()),
        "khz" => set.khz = Some(value.parse().map_err(|_| format!("not kHz: {value}"))?),
        "preset" => set.preset = Some(value.to_uppercase()),
        "power" => set.tx_power = Some(value.parse().map_err(|_| format!("not dBm: {value}"))?),
        "raw" => set.keep_raw = Some(match value {
            "on" => true,
            "off" => false,
            _ => return Err(format!("raw on or off, not {value}")),
        }),
        _ => return Err(format!("set region, khz, preset, power or raw, not {what}")),
    }
    Ok(set)
}

pub fn describe_settings(s: &Settings) -> String {
    format!("{} {}, {:+} dBm, region {}, RAW {}", mhz(s.khz), s.preset, s.tx_power, s.region, if s.keep_raw { "kept" } else { "not kept" })
}

fn describe(s: &State) -> String {
    let mut lines = vec![match s.job() {
        Job::None => format!("idle, region {}", s.region),
        Job::Scanning => format!(
            "scanning {} {}{}, {} s left, {} heard",
            mhz(s.khz),
            s.preset,
            if s.sweep { " (sweep)" } else { "" },
            s.secs_left,
            s.heard.len()
        ),
        Job::Sending => format!("sending {}…", s.sending),
    }];
    lines.extend(s.heard.iter().map(|h| format!("  {}", describe_heard(h))));
    lines.extend(s.settings.as_ref().filter(|_| s.job() == Job::None).map(|set| format!("settings: {}", describe_settings(set))));
    if !s.problem.is_empty() {
        lines.push(s.problem.clone());
    }
    lines.join("\n")
}

fn done_text(d: &Done) -> Result<String, String> {
    if d.error.is_empty() { Ok(d.summary.clone()) } else { Err(d.error.clone()) }
}

fn number(word: &str, max: u32, what: &str) -> Result<u32, String> {
    word.parse().ok().filter(|n| (1..=max).contains(n)).ok_or_else(|| format!("not {what} from 1 to {max}: {word}"))
}

fn scan(words: &[&str]) -> Result<Scan, String> {
    let mut scan = Scan::default();
    let mut numbers = Vec::new();
    for w in words {
        match *w {
            "fixed" => scan.fixed = true,
            "raw" => scan.keep_raw = true,
            n => numbers.push(n),
        }
    }
    match numbers.as_slice() {
        [] => {}
        [secs] => scan.secs = number(secs, TEXT_SCAN_MAX_SECS, "seconds")?,
        [secs, khz] => (scan.secs, scan.khz) = (number(secs, TEXT_SCAN_MAX_SECS, "seconds")?, number(khz, 1_000_000, "kHz")?),
        _ => return Err("scan [SECS] [KHZ] [fixed] [raw]".into()),
    }
    Ok(scan)
}

pub struct Text;

impl super::TextApi for Text {
    fn engine(&self) -> &'static str {
        NAME
    }

    fn parse(&self, text: &str) -> Result<Vec<u8>, String> {
        let w = super::words(text)?;
        let w: Vec<&str> = w.iter().map(String::as_str).collect();
        let op = match w.as_slice() {
            ["get"] => Op::Get(Get {}),
            ["scan", rest @ ..] => Op::Scan(scan(rest)?),
            ["send", name] => Op::Send(Send { name: name.to_string(), repeats: 0 }),
            ["send", name, n] => Op::Send(Send { name: name.to_string(), repeats: number(n, SEND_MAX_REPEATS, "repeats")? }),
            ["stop"] => Op::Stop(Stop {}),
            ["list"] => Op::List(List {}),
            ["show", name] => Op::Show(Show { name: name.to_string() }),
            ["delete", name] => Op::Delete(Delete { name: name.to_string() }),
            ["rename", name, to] => Op::Rename(Rename { name: name.to_string(), to: to.to_string() }),
            ["put", name, rest @ ..] => Op::Put(Put::parse(name, rest)?),
            ["set", what, value] => Op::Set(set(what, value)?),
            _ => return Err(format!("subghz: {}", self.usage())),
        };
        Ok(call(op))
    }

    fn needs_control(&self, call: &[u8]) -> bool {
        needs_control(call)
    }

    fn input(&self, data: &[u8], input: String) -> Option<Vec<u8>> {
        match decode(data)? {
            Op::Put(put) => Some(call(Op::Put(Put { text: input, ..put }))),
            _ => None,
        }
    }

    fn reply(&self, data: &[u8]) -> String {
        let Ok(r) = Reply::decode(data) else { return "undecodable reply".into() };
        match r.answer {
            Some(answer) => super::files::text(answer, "no signals"),
            None => describe(&r.state.unwrap_or_default()),
        }
    }

    fn event(&self, data: &[u8]) -> String {
        match Event::decode(data).map(|e| e.happened) {
            Ok(Some(Happened::State(s))) => describe(&s),
            Ok(Some(Happened::Done(d))) => done_text(&d).unwrap_or_else(|e| format!("failed: {e}")),
            Ok(Some(Happened::Heard(h))) => format!("heard {}", describe_heard(&h)),
            Ok(None) => "empty event".into(),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn pending(&self, call: &[u8], reply: &[u8]) -> bool {
        let job = match decode(call) {
            Some(Op::Scan(_)) => Job::Scanning,
            Some(Op::Send(_)) => Job::Sending,
            _ => return false,
        };
        Reply::decode(reply).is_ok_and(|r| r.state.is_some_and(|s| s.job() == job))
    }

    fn finished(&self, call: &[u8], event: &[u8]) -> Option<Result<String, String>> {
        let job = match decode(call)? {
            Op::Scan(_) => Job::Scanning,
            Op::Send(_) => Job::Sending,
            _ => return None,
        };
        let Happened::Done(d) = Event::decode(event).ok()?.happened? else { return None };
        (d.job() == job).then(|| done_text(&d))
    }

    fn usage(&self) -> &'static str {
        "get | scan [SECS] [KHZ] [fixed] [raw] | send NAME [REPEATS] | stop | list | show NAME | delete NAME | rename NAME TO | put NAME [replace] < FILE | set region EU|US | set khz KHZ | set preset NAME | set power DBM | set raw on|off"
    }
}
