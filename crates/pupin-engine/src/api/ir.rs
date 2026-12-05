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
/// A held send stops this long after the last `Send` that renewed it.
pub const HOLD_RENEW_MS: u64 = 300;
/// A held send stops after this long, renewed or not.
pub const HOLD_MAX_SECS: u64 = 60;

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17")]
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
    #[prost(message, tag = "11")]
    Buttons(Buttons),
    #[prost(message, tag = "12")]
    RenameButton(RenameButton),
    #[prost(message, tag = "13")]
    DeleteButton(DeleteButton),
    #[prost(message, tag = "14")]
    Library(Library),
    #[prost(message, tag = "15")]
    Sweep(CodeAt),
    #[prost(message, tag = "16")]
    SendCode(CodeAt),
    #[prost(message, tag = "17")]
    SaveCode(SaveCode),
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

/// Sends a saved button. With `hold` it is sent again and again until `Stop`, or until
/// [`HOLD_RENEW_MS`] pass without a `Send` of the same button renewing it, at most
/// [`HOLD_MAX_SECS`].
#[derive(Clone, PartialEq, Message)]
pub struct Send {
    #[prost(string, tag = "1")]
    pub remote: String,
    #[prost(string, tag = "2")]
    pub button: String,
    #[prost(bool, tag = "3")]
    pub hold: bool,
}

/// A saved remote's buttons, answered in [`Reply::remote`].
#[derive(Clone, PartialEq, Message)]
pub struct Buttons {
    #[prost(string, tag = "1")]
    pub remote: String,
}

/// Refused when the remote has a button named `to` already.
#[derive(Clone, PartialEq, Message)]
pub struct RenameButton {
    #[prost(string, tag = "1")]
    pub remote: String,
    #[prost(string, tag = "2")]
    pub button: String,
    #[prost(string, tag = "3")]
    pub to: String,
}

/// The remote stays, even with no buttons left.
#[derive(Clone, PartialEq, Message)]
pub struct DeleteButton {
    #[prost(string, tag = "1")]
    pub remote: String,
    #[prost(string, tag = "2")]
    pub button: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Remote {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(message, repeated, tag = "2")]
    pub buttons: Vec<Button>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Button {
    #[prost(string, tag = "1")]
    pub name: String,
    /// What it sends, e.g. "NEC 04/08" or "RAW 38 kHz, 67 pulses".
    #[prost(string, tag = "2")]
    pub signal: String,
    #[prost(bool, tag = "3")]
    pub sendable: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Library {
    /// Empty lists the device kinds. A kind lists its brands and their buttons.
    #[prost(string, tag = "1")]
    pub kind: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct LibraryList {
    #[prost(message, repeated, tag = "1")]
    pub entries: Vec<LibraryEntry>,
}

#[derive(Clone, PartialEq, Message)]
pub struct LibraryEntry {
    /// An empty brand means all brands under the selected kind.
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint32, tag = "2")]
    pub count: u32,
    #[prost(message, repeated, tag = "3")]
    pub buttons: Vec<LibraryButton>,
}

#[derive(Clone, PartialEq, Message)]
pub struct LibraryButton {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint32, tag = "2")]
    pub count: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct CodeAt {
    #[prost(string, tag = "1")]
    pub kind: String,
    #[prost(string, tag = "2")]
    pub brand: String,
    #[prost(string, tag = "3")]
    pub button: String,
    /// Zero-based index into this button's codes.
    #[prost(uint32, tag = "4")]
    pub index: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Code {
    #[prost(message, optional, tag = "1")]
    pub at: Option<CodeAt>,
    #[prost(uint32, tag = "2")]
    pub total: u32,
    #[prost(string, tag = "3")]
    pub proto: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct SaveCode {
    #[prost(message, optional, tag = "1")]
    pub code: Option<CodeAt>,
    #[prost(string, tag = "2")]
    pub remote: String,
    #[prost(string, tag = "3")]
    pub button_name: String,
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
    Sweeping = 3,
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
    #[prost(message, optional, tag = "6")]
    pub code: Option<Code>,
}

/// Every reply: the state, and what a `List` or `Read` asked for.
#[derive(Clone, PartialEq, Message)]
pub struct Reply {
    #[prost(message, optional, tag = "1")]
    pub state: Option<State>,
    #[prost(oneof = "Answer", tags = "2, 3, 4")]
    pub answer: Option<Answer>,
    /// What `Buttons` asked for.
    #[prost(message, optional, tag = "5")]
    pub remote: Option<Remote>,
    #[prost(message, optional, tag = "6")]
    pub library: Option<LibraryList>,
}

/// A job finished; an empty `error` is success. `summary` is the signal a learn heard, or how
/// many times a held send went out.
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
    #[prost(message, tag = "3")]
    Code(Code),
}

pub fn call(op: Op) -> Vec<u8> {
    Call { op: Some(op) }.encode_to_vec()
}

pub fn decode(call: &[u8]) -> Option<Op> {
    Call::decode(call).ok()?.op
}

pub fn needs_control(call: &[u8]) -> bool {
    !matches!(decode(call), Some(Op::Get(_) | Op::List(_) | Op::Show(_) | Op::Buttons(_) | Op::Library(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

pub fn reply(state: State, answer: Option<Answer>) -> Vec<u8> {
    Reply { state: Some(state), answer, ..Reply::default() }.encode_to_vec()
}

pub fn remote_reply(state: State, remote: Remote) -> Vec<u8> {
    Reply { state: Some(state), remote: Some(remote), ..Reply::default() }.encode_to_vec()
}

pub fn library_reply(state: State, library: LibraryList) -> Vec<u8> {
    Reply { state: Some(state), library: Some(library), ..Reply::default() }.encode_to_vec()
}

fn describe_remote(r: &Remote) -> String {
    if r.buttons.is_empty() {
        return format!("{}: no buttons", r.name);
    }
    let lines = r.buttons.iter().map(|b| format!("{}: {}{}", b.name, b.signal, if b.sendable { "" } else { " (cannot be sent)" }));
    lines.collect::<Vec<_>>().join("\n")
}

fn describe(s: &State) -> String {
    let mut words = vec![match s.job() {
        Job::None => "idle".to_string(),
        Job::Learning => "learning…".into(),
        Job::Sending => format!("sending {}…", s.sending),
        Job::Sweeping => "sweeping…".into(),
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
        Op::Send(_) | Op::SendCode(_) => Some(Job::Sending),
        _ => None,
    }
}

fn done_text(d: &Done) -> Result<String, String> {
    match d.job() {
        _ if !d.error.is_empty() => Err(d.error.clone()),
        Job::Learning => Ok(format!("learned {}", d.summary)),
        Job::Sweeping => Ok(d.summary.clone()),
        _ if !d.summary.is_empty() => Ok(format!("sent {}", d.summary)),
        _ => Ok("sent".into()),
    }
}

fn code_at(kind: &str, brand: &str, button: &str, index: &str) -> Result<CodeAt, String> {
    let index = index.parse().map_err(|_| format!("invalid zero-based code index: {index}"))?;
    Ok(CodeAt { kind: kind.into(), brand: brand.into(), button: button.into(), index })
}

fn library_text(list: LibraryList) -> String {
    list.entries.iter().map(|entry| {
        let name = if entry.name.is_empty() { "All brands" } else { &entry.name };
        let buttons = entry.buttons.iter().map(|b| format!("{} ({})", b.name, b.count)).collect::<Vec<_>>().join(", ");
        if buttons.is_empty() { format!("{name}: {} codes", entry.count) } else { format!("{name}: {} codes; {buttons}", entry.count) }
    }).collect::<Vec<_>>().join("\n")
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
            ["send", _, _] => Op::Send(Send { remote: w[1].into(), button: w[2].into(), hold: false }),
            ["send", _, _, "hold"] => Op::Send(Send { remote: w[1].into(), button: w[2].into(), hold: true }),
            ["library"] => Op::Library(Library::default()),
            ["library", kind] => Op::Library(Library { kind: (*kind).into() }),
            ["sweep", kind, brand, button] => Op::Sweep(code_at(kind, brand, button, "0")?),
            ["sweep", kind, brand, button, index] => Op::Sweep(code_at(kind, brand, button, index)?),
            ["send-code", kind, brand, button, index] => Op::SendCode(code_at(kind, brand, button, index)?),
            ["save-code", kind, brand, button, index, remote, name] => Op::SaveCode(SaveCode {
                code: Some(code_at(kind, brand, button, index)?), remote: (*remote).into(), button_name: (*name).into(),
            }),
            ["buttons", remote] => Op::Buttons(Buttons { remote: remote.to_string() }),
            ["stop"] => Op::Stop(Stop {}),
            ["list"] => Op::List(List {}),
            ["show", name] => Op::Show(Show { name: name.to_string() }),
            ["delete", name] => Op::Delete(Delete { name: name.to_string() }),
            ["delete", _, _] => Op::DeleteButton(DeleteButton { remote: w[1].into(), button: w[2].into() }),
            ["rename", name, to] => Op::Rename(Rename { name: name.to_string(), to: to.to_string() }),
            ["rename", _, _, _] => Op::RenameButton(RenameButton { remote: w[1].into(), button: w[2].into(), to: w[3].into() }),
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
        match (r.answer, r.remote, r.library) {
            (Some(answer), _, _) => super::files::text(answer, "no remotes"),
            (None, Some(remote), _) => describe_remote(&remote),
            (None, None, Some(library)) => library_text(library),
            (None, None, None) => describe(&r.state.unwrap_or_default()),
        }
    }

    fn event(&self, data: &[u8]) -> String {
        match Event::decode(data).map(|e| e.happened) {
            Ok(Some(Happened::State(s))) => describe(&s),
            Ok(Some(Happened::Done(d))) => done_text(&d).unwrap_or_else(|e| format!("failed: {e}")),
            Ok(Some(Happened::Code(code))) => match code.at {
                Some(at) => format!("{} {}/{} {}", at.button, at.index.saturating_add(1), code.total, code.proto),
                None => "no code".into(),
            },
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
        "get | learn [SECS] | save REMOTE BUTTON | send REMOTE BUTTON [hold] | stop | list | show REMOTE | buttons REMOTE | delete REMOTE [BUTTON] | rename REMOTE [BUTTON] TO | put REMOTE [replace] < FILE | library [KIND] | sweep KIND BRAND BUTTON [INDEX] | send-code KIND BRAND BUTTON INDEX | save-code KIND BRAND BUTTON INDEX REMOTE NAME"
    }
}
