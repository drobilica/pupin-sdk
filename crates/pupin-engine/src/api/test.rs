//! The `test` engine's API: ping, one number that only the controller may set, and a job that
//! keeps the engine busy for a while. Proves the framework without touching hardware.

use prost::{Message, Oneof};

pub const NAME: &str = "test";

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    #[prost(message, tag = "1")]
    Ping(Ping),
    #[prost(message, tag = "2")]
    Get(Get),
    #[prost(message, tag = "3")]
    Set(Set),
    #[prost(message, tag = "4")]
    Job(Job),
}

#[derive(Clone, PartialEq, Message)]
pub struct Ping {}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

#[derive(Clone, PartialEq, Message)]
pub struct Set {
    #[prost(uint32, tag = "1")]
    pub value: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Job {
    #[prost(uint32, tag = "1")]
    pub ms: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Reply {
    #[prost(string, tag = "1")]
    pub pong: String,
    #[prost(uint32, tag = "2")]
    pub value: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Event {
    #[prost(uint32, tag = "1")]
    pub value: u32,
    #[prost(bool, tag = "2")]
    pub job_done: bool,
}

pub fn call(op: Op) -> Vec<u8> {
    Call { op: Some(op) }.encode_to_vec()
}

pub fn decode(call: &[u8]) -> Option<Op> {
    Call::decode(call).ok()?.op
}

/// The one place that says which calls change something.
pub fn needs_control(call: &[u8]) -> bool {
    !matches!(decode(call), Some(Op::Ping(_) | Op::Get(_)))
}

pub struct Text;

impl super::TextApi for Text {
    fn engine(&self) -> &'static str {
        NAME
    }

    fn parse(&self, words: &str) -> Result<Vec<u8>, String> {
        let number = |v: &str| v.parse().map_err(|_| format!("not a number: {v}"));
        let op = match words.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["ping"] => Op::Ping(Ping {}),
            ["get"] => Op::Get(Get {}),
            ["set", v] => Op::Set(Set { value: number(v)? }),
            ["job", ms] => Op::Job(Job { ms: number(ms)? }),
            _ => return Err(format!("test: {}", self.usage())),
        };
        Ok(call(op))
    }

    fn needs_control(&self, call: &[u8]) -> bool {
        needs_control(call)
    }

    fn reply(&self, data: &[u8]) -> String {
        match Reply::decode(data) {
            Ok(r) if !r.pong.is_empty() => r.pong,
            Ok(r) => format!("value {}", r.value),
            Err(e) => format!("undecodable reply: {e}"),
        }
    }

    fn event(&self, data: &[u8]) -> String {
        match Event::decode(data) {
            Ok(e) if e.job_done => "job done".into(),
            Ok(e) => format!("changed {}", e.value),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn pending(&self, call: &[u8], _reply: &[u8]) -> bool {
        matches!(decode(call), Some(Op::Job(_)))
    }

    fn finished(&self, _call: &[u8], event: &[u8]) -> Option<Result<String, String>> {
        Event::decode(event).ok().filter(|e| e.job_done).map(|_| Ok("job done".into()))
    }

    fn usage(&self) -> &'static str {
        "ping | get | set N | job MS"
    }
}
