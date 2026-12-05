//! The `wifi` engine's API: the radio, networks in range, connecting and forgetting, and
//! turning Wi-Fi off a while after the screen goes off.

use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "wifi";

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4, 5, 6, 7, 8")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    /// The state as the engine knows it; a read starts when that may be stale.
    #[prost(message, tag = "1")]
    Get(Get),
    /// A fresh list without forcing a scan.
    #[prost(message, tag = "2")]
    Refresh(Refresh),
    #[prost(message, tag = "3")]
    Scan(Scan),
    #[prost(message, tag = "4")]
    SetRadio(SetRadio),
    #[prost(message, tag = "5")]
    Connect(Connect),
    /// Every saved profile with this SSID, in range or not.
    #[prost(message, tag = "6")]
    Forget(Forget),
    #[prost(message, tag = "7")]
    SetIdleOff(SetIdleOff),
    /// Forgets every saved network and restores the idle-off default.
    #[prost(message, tag = "8")]
    Reset(Reset),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

#[derive(Clone, PartialEq, Message)]
pub struct Refresh {}

#[derive(Clone, PartialEq, Message)]
pub struct Scan {}

#[derive(Clone, PartialEq, Message)]
pub struct SetRadio {
    #[prost(bool, tag = "1")]
    pub on: bool,
}

/// A saved network connects with its saved password when none is given.
#[derive(Clone, PartialEq, Message)]
pub struct Connect {
    #[prost(string, tag = "1")]
    pub ssid: String,
    #[prost(string, optional, tag = "2")]
    pub password: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Forget {
    #[prost(string, tag = "1")]
    pub ssid: String,
}

/// Seconds after the screen goes off until the radio turns off; 0 is never.
#[derive(Clone, PartialEq, Message)]
pub struct SetIdleOff {
    #[prost(uint32, tag = "1")]
    pub seconds: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Reset {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Job {
    None = 0,
    Reading = 1,
    Scanning = 2,
    TurningOn = 3,
    TurningOff = 4,
    Connecting = 5,
    Forgetting = 6,
    Resetting = 7,
}

/// One entry per SSID, the strongest access point's signal.
#[derive(Clone, PartialEq, Message)]
pub struct Network {
    #[prost(string, tag = "1")]
    pub ssid: String,
    /// 0 to 100.
    #[prost(uint32, tag = "2")]
    pub signal: u32,
    #[prost(bool, tag = "3")]
    pub secure: bool,
    #[prost(bool, tag = "4")]
    pub wep: bool,
    /// 802.1X: needs more than a password.
    #[prost(bool, tag = "5")]
    pub enterprise: bool,
    #[prost(bool, tag = "6")]
    pub active: bool,
    #[prost(bool, tag = "7")]
    pub saved: bool,
}

/// One access point (BSSID), hidden ones included.
#[derive(Clone, PartialEq, Message)]
pub struct Ap {
    #[prost(string, tag = "1")]
    pub bssid: String,
    #[prost(string, tag = "2")]
    pub ssid: String,
    #[prost(uint32, tag = "3")]
    pub channel: u32,
    #[prost(uint32, tag = "4")]
    pub freq_mhz: u32,
    #[prost(uint32, tag = "5")]
    pub signal: u32,
    /// As NetworkManager says it, e.g. "WPA2 WPA3"; empty when open.
    #[prost(string, tag = "6")]
    pub security: String,
    #[prost(bool, tag = "7")]
    pub active: bool,
    /// Channel width; 0 when unknown.
    #[prost(uint32, tag = "8")]
    pub width_mhz: u32,
}

/// Every reply, and the state event.
#[derive(Clone, PartialEq, Message)]
pub struct State {
    /// A Wi-Fi device and NetworkManager are there.
    #[prost(bool, tag = "1")]
    pub present: bool,
    #[prost(bool, tag = "2")]
    pub radio: bool,
    /// The device is up, past "unavailable".
    #[prost(bool, tag = "3")]
    pub ready: bool,
    #[prost(string, tag = "4")]
    pub device: String,
    /// The SSID connected to; empty when none.
    #[prost(string, tag = "5")]
    pub connected: String,
    #[prost(string, tag = "6")]
    pub ip: String,
    #[prost(uint32, tag = "7")]
    pub idle_off_s: u32,
    /// The radio is off because the screen was off for the idle-off time.
    #[prost(bool, tag = "8")]
    pub idled: bool,
    #[prost(enumeration = "Job", tag = "9")]
    pub job: i32,
    #[prost(string, tag = "10")]
    pub job_ssid: String,
    #[prost(message, repeated, tag = "11")]
    pub networks: Vec<Network>,
    #[prost(message, repeated, tag = "12")]
    pub aps: Vec<Ap>,
}

/// A job finished; an empty `error` is success.
#[derive(Clone, PartialEq, Message)]
pub struct Done {
    #[prost(enumeration = "Job", tag = "1")]
    pub job: i32,
    #[prost(string, tag = "2")]
    pub ssid: String,
    #[prost(string, tag = "3")]
    pub error: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Event {
    #[prost(oneof = "Happened", tags = "1, 2")]
    pub happened: Option<Happened>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Happened {
    #[prost(message, tag = "1")]
    State(State),
    #[prost(message, tag = "2")]
    Done(Done),
}

pub fn call(op: Op) -> Vec<u8> {
    Call { op: Some(op) }.encode_to_vec()
}

pub fn decode(call: &[u8]) -> Option<Op> {
    Call::decode(call).ok()?.op
}

pub fn needs_control(call: &[u8]) -> bool {
    !matches!(decode(call), Some(Op::Get(_) | Op::Refresh(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

/// WPA takes 8 to 63 characters or 64 hex digits; WEP 5 or 13 characters, or 10 or 26 hex digits.
pub fn password_ok(pw: &str, wep: bool) -> bool {
    let n = pw.chars().count();
    let hex = pw.chars().all(|c| c.is_ascii_hexdigit());
    if wep { matches!(n, 5 | 13) || (hex && matches!(n, 10 | 26)) } else { (8..=63).contains(&n) || (hex && n == 64) }
}

/// A signal percentage as dBm, the way every client shows it.
pub fn dbm(signal: u32) -> i32 {
    signal.min(100) as i32 / 2 - 100
}

fn describe_ap(ap: &Ap) -> String {
    let mut words = vec![if ap.active { "*" } else { " " }.to_string(), ap.bssid.clone(), if ap.ssid.is_empty() { "(hidden)".into() } else { ap.ssid.clone() }];
    words.push(format!("ch {} {} MHz", ap.channel, ap.freq_mhz));
    if ap.width_mhz > 0 {
        words.push(format!("{} MHz wide", ap.width_mhz));
    }
    words.push(format!("{} dBm", dbm(ap.signal)));
    words.push(if ap.security.is_empty() { "open".into() } else { ap.security.clone() });
    words.join(" ")
}

fn job_name(job: Job) -> &'static str {
    match job {
        Job::None => "idle",
        Job::Reading => "reading",
        Job::Scanning => "scanning",
        Job::TurningOn => "turning on",
        Job::TurningOff => "turning off",
        Job::Connecting => "connecting",
        Job::Forgetting => "forgetting",
        Job::Resetting => "resetting",
    }
}

fn describe(s: &State) -> String {
    if !s.present {
        return if s.job() == Job::None { "no Wi-Fi".into() } else { format!("{}…", job_name(s.job())) };
    }
    let mut head = vec![format!("radio {}", if s.radio { "on" } else if s.idled { "off (idle)" } else { "off" })];
    if !s.connected.is_empty() {
        head.push(format!("connected to {}{}", s.connected, if s.ip.is_empty() { String::new() } else { format!(" ({})", s.ip) }));
    }
    head.push(if s.idle_off_s == 0 { "idle-off never".into() } else { format!("idle-off {} s", s.idle_off_s) });
    if s.job() != Job::None {
        head.push(format!("{} {}", job_name(s.job()), s.job_ssid).trim_end().to_string());
    }
    let mut lines = vec![head.join(", ")];
    for n in &s.networks {
        let mut tags = vec![if n.enterprise { "802.1X" } else if n.wep { "WEP" } else if n.secure { "secure" } else { "open" }];
        if n.saved {
            tags.push("saved");
        }
        lines.push(format!("{} {} {}% {}", if n.active { "*" } else { " " }, n.ssid, n.signal, tags.join(" ")));
    }
    if !s.aps.is_empty() {
        lines.push("access points:".into());
        lines.extend(s.aps.iter().map(describe_ap));
    }
    lines.join("\n")
}

/// The job a call starts and the SSID it is about; none for calls that finish in their reply.
fn job_of(op: &Op) -> Option<(Job, &str)> {
    Some(match op {
        Op::Get(_) | Op::Refresh(_) => (Job::Reading, ""),
        Op::Scan(_) => (Job::Scanning, ""),
        Op::SetRadio(r) => (if r.on { Job::TurningOn } else { Job::TurningOff }, ""),
        Op::Connect(c) => (Job::Connecting, c.ssid.as_str()),
        Op::Forget(f) => (Job::Forgetting, f.ssid.as_str()),
        Op::Reset(_) => (Job::Resetting, ""),
        Op::SetIdleOff(_) => return None,
    })
}

fn done_text(d: &Done) -> Result<String, String> {
    let what = format!("{} {}", job_name(d.job()), d.ssid);
    if d.error.is_empty() { Ok(format!("{} done", what.trim_end())) } else { Err(format!("{} failed: {}", what.trim_end(), d.error)) }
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
            ["refresh"] => Op::Refresh(Refresh {}),
            ["scan"] => Op::Scan(Scan {}),
            ["radio", "on"] => Op::SetRadio(SetRadio { on: true }),
            ["radio", "off"] => Op::SetRadio(SetRadio { on: false }),
            ["connect", ssid] => Op::Connect(Connect { ssid: ssid.to_string(), password: None }),
            ["connect", ssid, pw] => Op::Connect(Connect { ssid: ssid.to_string(), password: Some(pw.to_string()) }),
            ["forget", ssid] => Op::Forget(Forget { ssid: ssid.to_string() }),
            ["idle-off", s] => Op::SetIdleOff(SetIdleOff { seconds: s.parse().map_err(|_| format!("not a number: {s}"))? }),
            ["reset"] => Op::Reset(Reset {}),
            _ => return Err(format!("wifi: {}", self.usage())),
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
            Ok(None) => "empty event".into(),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn pending(&self, call: &[u8], reply: &[u8]) -> bool {
        decode(call).is_some_and(|op| job_of(&op).is_some()) && State::decode(reply).is_ok_and(|s| s.job() != Job::None)
    }

    /// The Done of the job the call started; for a read, any Done, as each leaves a fresh state.
    fn finished(&self, call: &[u8], event: &[u8]) -> Option<Result<String, String>> {
        let op = decode(call)?;
        let (job, ssid) = job_of(&op)?;
        let Happened::Done(d) = Event::decode(event).ok()?.happened? else { return None };
        (job == Job::Reading || (d.job() == job && d.ssid == ssid)).then(|| done_text(&d))
    }

    fn usage(&self) -> &'static str {
        "get | refresh | scan | radio on|off | connect SSID [PASSWORD] | forget SSID | idle-off SECONDS | reset (quote SSIDs with spaces)"
    }
}
