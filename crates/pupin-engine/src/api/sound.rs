//! The `sound` engine's API: the volume and mute of the default output.

use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "sound";

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    #[prost(message, tag = "1")]
    Get(Get),
    #[prost(message, tag = "2")]
    SetVolume(SetVolume),
    /// One 5 % step, at most 100 %.
    #[prost(message, tag = "3")]
    Step(Step),
    #[prost(message, tag = "4")]
    SetMute(SetMute),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

/// 0 to 100.
#[derive(Clone, PartialEq, Message)]
pub struct SetVolume {
    #[prost(uint32, tag = "1")]
    pub pct: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Step {
    #[prost(bool, tag = "1")]
    pub up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Mute {
    Off = 0,
    On = 1,
    Toggle = 2,
}

#[derive(Clone, PartialEq, Message)]
pub struct SetMute {
    #[prost(enumeration = "Mute", tag = "1")]
    pub mode: i32,
}

/// Every reply, and the state event.
#[derive(Clone, PartialEq, Message)]
pub struct State {
    /// A default output is there.
    #[prost(bool, tag = "1")]
    pub available: bool,
    #[prost(uint32, tag = "2")]
    pub volume: u32,
    #[prost(bool, tag = "3")]
    pub muted: bool,
    /// The default output's description, e.g. "Built-in Audio Stereo".
    #[prost(string, tag = "4")]
    pub output: String,
    /// A change or a read is on its way.
    #[prost(bool, tag = "5")]
    pub busy: bool,
    /// Why there is no output, when there is none.
    #[prost(string, tag = "6")]
    pub problem: String,
}

/// A job finished; an empty `error` is success.
#[derive(Clone, PartialEq, Message)]
pub struct Done {
    #[prost(string, tag = "1")]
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
    !matches!(decode(call), Some(Op::Get(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

fn describe(s: &State) -> String {
    if !s.available {
        return if s.busy { "reading…".into() } else { format!("no sound output: {}", s.problem) };
    }
    let mut words = vec![format!("volume {}%", s.volume)];
    if s.muted {
        words.push("muted".into());
    }
    words.push(format!("output {}", s.output));
    words.join(", ")
}

pub struct Text;

impl super::TextApi for Text {
    fn engine(&self) -> &'static str {
        NAME
    }

    fn parse(&self, words: &str) -> Result<Vec<u8>, String> {
        let mute = |mode: Mute| Op::SetMute(SetMute { mode: mode as i32 });
        let op = match words.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["get"] => Op::Get(Get {}),
            ["volume", v] => Op::SetVolume(SetVolume { pct: v.parse().ok().filter(|p| *p <= 100).ok_or_else(|| format!("not a volume from 0 to 100: {v}"))? }),
            ["up"] => Op::Step(Step { up: true }),
            ["down"] => Op::Step(Step { up: false }),
            ["mute"] => mute(Mute::Toggle),
            ["mute", "on"] => mute(Mute::On),
            ["mute", "off"] => mute(Mute::Off),
            _ => return Err(format!("sound: {}", self.usage())),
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
            Ok(Some(Happened::Done(d))) if d.error.is_empty() => "done".into(),
            Ok(Some(Happened::Done(d))) => format!("failed: {}", d.error),
            Ok(None) => "empty event".into(),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn pending(&self, _call: &[u8], reply: &[u8]) -> bool {
        State::decode(reply).is_ok_and(|s| s.busy)
    }

    /// Jobs run in order, so the next Done after a busy reply is this call's.
    fn finished(&self, _call: &[u8], event: &[u8]) -> Option<Result<String, String>> {
        match Event::decode(event).ok()?.happened? {
            Happened::Done(d) if d.error.is_empty() => Some(Ok("done".into())),
            Happened::Done(d) => Some(Err(format!("failed: {}", d.error))),
            Happened::State(_) => None,
        }
    }

    fn usage(&self) -> &'static str {
        "get | volume PCT | up | down | mute [on|off]"
    }
}
