//! The `ir` engine's API: learn a remote's button, save it, send it, and the saved remotes.
//! Remotes are Flipper `.ir` files, named without the extension.

use super::files::{Answer, Put, Rename};
use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "ir";
/// How long a learn waits for a signal when the call gives no time.
pub const LEARN_SECS: u32 = 20;
pub const LEARN_MAX_SECS: u32 = 60;
/// The text form's limit: `megalink` waits 60 s for a job to end.
const TEXT_LEARN_MAX_SECS: u32 = 50;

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
    Learn(Learn),
    #[prost(message, tag = "3")]
    Save(Save),
    #[prost(message, tag = "4")]
    Send(Send),
    #[prost(message, tag = "5")]
    Stop(Stop),
    #[prost(message, tag = "6")]
    List(List),
    #[prost(message, tag = "7")]
    Show(Show),
    #[prost(message, tag = "8")]
    Delete(Delete),
    #[prost(message, tag = "9")]
    Rename(Rename),
    #[prost(message, tag = "10")]
    Put(Put),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

/// Waits for one signal, at most `secs` (0: [`LEARN_SECS`], at most [`LEARN_MAX_SECS`]).
#[derive(Clone, PartialEq, Message)]
pub struct Learn {
    #[prost(uint32, tag = "1")]
    pub secs: u32,
}

/// Adds the learned signal to `remote` as `button`, making the remote when it is new.
#[derive(Clone, PartialEq, Message)]
pub struct Save {
    #[prost(string, tag = "1")]
    pub remote: String,
    #[prost(string, tag = "2")]
    pub button: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Send {
    #[prost(string, tag = "1")]
    pub remote: String,
    #[prost(string, tag = "2")]
    pub button: String,
}

/// Ends a learn.
#[derive(Clone, PartialEq, Message)]
pub struct Stop {}

/// The saved remotes' names.
#[derive(Clone, PartialEq, Message)]
pub struct List {}

/// A saved remote's file.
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
    Learning = 1,
    Sending = 2,
}

#[derive(Clone, PartialEq, Message)]
pub struct State {
    #[prost(enumeration = "Job", tag = "1")]
    pub job: i32,
    /// What is being sent: `remote/button`.
    #[prost(string, tag = "2")]
    pub sending: String,
    /// The learned signal, e.g. "NEC 04/08"; empty when nothing was learned.
    #[prost(string, tag = "3")]
    pub learned: String,
    /// The learned signal can be sent back.
    #[prost(bool, tag = "4")]
    pub sendable: bool,
    /// Why IR does not work, when it does not.
    #[prost(string, tag = "5")]
    pub problem: String,
}

/// Every reply: the state, and what a `List` or `Read` asked for.
#[derive(Clone, PartialEq, Message)]
pub struct Reply {
    #[prost(message, optional, tag = "1")]
    pub state: Option<State>,
    #[prost(oneof = "Answer", tags = "2, 3, 4")]
    pub answer: Option<Answer>,
}

/// A job finished; an empty `error` is success. `summary` is the signal a learn heard.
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
    !matches!(decode(call), Some(Op::Get(_) | Op::List(_) | Op::Show(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

pub fn reply(state: State, answer: Option<Answer>) -> Vec<u8> {
    Reply { state: Some(state), answer }.encode_to_vec()
}

fn describe(s: &State) -> String {
    let mut words = vec![match s.job() {
        Job::None => "idle".to_string(),
        Job::Learning => "learning…".into(),
        Job::Sending => format!("sending {}…", s.sending),
    }];
    if !s.learned.is_empty() {
        words.push(format!("learned {}{}", s.learned, if s.sendable { "" } else { " (cannot be sent)" }));
    }
    if !s.problem.is_empty() {
        words.push(s.problem.clone());
    }
    words.join(", ")
}

/// The job a call starts; none for calls that finish in their reply.
fn job_of(op: &Op) -> Option<Job> {
    match op {
        Op::Learn(_) => Some(Job::Learning),
        Op::Send(_) => Some(Job::Sending),
        _ => None,
    }
}

fn done_text(d: &Done) -> Result<String, String> {
    match d.job() {
        _ if !d.error.is_empty() => Err(d.error.clone()),
        Job::Learning => Ok(format!("learned {}", d.summary)),
        _ => Ok("sent".into()),
    }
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
            ["learn"] => Op::Learn(Learn { secs: 0 }),
            ["learn", s] => Op::Learn(Learn { secs: s.parse().ok().filter(|s| (1..=TEXT_LEARN_MAX_SECS).contains(s)).ok_or_else(|| format!("not 1 to {TEXT_LEARN_MAX_SECS} seconds: {s}"))? }),
            ["save", _, _] => Op::Save(Save { remote: w[1].into(), button: w[2].into() }),
            ["send", _, _] => Op::Send(Send { remote: w[1].into(), button: w[2].into() }),
            ["stop"] => Op::Stop(Stop {}),
            ["list"] => Op::List(List {}),
            ["show", name] => Op::Show(Show { name: name.to_string() }),
            ["delete", name] => Op::Delete(Delete { name: name.to_string() }),
            ["rename", name, to] => Op::Rename(Rename { name: name.to_string(), to: to.to_string() }),
            ["put", name, rest @ ..] => Op::Put(Put::parse(name, rest)?),
            _ => return Err(format!("ir: {}", self.usage())),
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
            Some(answer) => super::files::text(answer, "no remotes"),
            None => describe(&r.state.unwrap_or_default()),
        }
    }

    fn event(&self, data: &[u8]) -> String {
        match Event::decode(data).map(|e| e.happened) {
            Ok(Some(Happened::State(s))) => describe(&s),
            Ok(Some(Happened::Done(d))) => done_text(&d).unwrap_or_else(|e| format!("failed: {e}")),
            Ok(None) => "empty event".into(),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn pending(&self, call: &[u8], reply: &[u8]) -> bool {
        decode(call).is_some_and(|op| job_of(&op).is_some()) && Reply::decode(reply).is_ok_and(|r| r.state.is_some_and(|s| s.job() != Job::None))
    }

    /// The Done of the job the call started: one job runs at a time.
    fn finished(&self, call: &[u8], event: &[u8]) -> Option<Result<String, String>> {
        let job = job_of(&decode(call)?)?;
        let Happened::Done(d) = Event::decode(event).ok()?.happened? else { return None };
        (d.job() == job).then(|| done_text(&d))
    }

    fn usage(&self) -> &'static str {
        "get | learn [SECS] | save REMOTE BUTTON | send REMOTE BUTTON | stop | list | show REMOTE | delete REMOTE | rename REMOTE TO | put REMOTE [replace] < FILE"
    }
}
