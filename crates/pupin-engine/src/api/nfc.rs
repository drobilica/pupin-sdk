//! The `nfc` engine's API: read a tag, save it, emulate a saved one, and the saved tags.
//! Tags are Flipper `.nfc` files, named without the extension.

use super::files::{Answer, Put, Rename};
use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "nfc";
/// How long a read waits for a tag when the call gives no time.
pub const READ_SECS: u32 = 20;
pub const READ_MAX_SECS: u32 = 60;
pub const EMULATE_SECS: u32 = 60;
pub const EMULATE_MAX_SECS: u32 = 600;
/// The text form's limit: `megalink` waits 60 s for a job to end.
const TEXT_READ_MAX_SECS: u32 = 50;

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    #[prost(message, tag = "1")]
    Get(Get),
    #[prost(message, tag = "2")]
    Read(Read),
    #[prost(message, tag = "3")]
    Save(Save),
    #[prost(message, tag = "4")]
    Emulate(Emulate),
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
    ReadSectors(ReadSectors),
    #[prost(message, tag = "12")]
    Write(Write),
    #[prost(message, tag = "13")]
    Figures(Figures),
    #[prost(message, tag = "14")]
    NewId(FigureName),
    #[prost(message, tag = "15")]
    Restore(FigureName),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Technology {
    A = 0,
    B = 1,
    F = 2,
    V = 3,
    Auto = 4,
}

/// Waits for one tag, at most `secs` (0: [`READ_SECS`], at most [`READ_MAX_SECS`]).
#[derive(Clone, PartialEq, Message)]
pub struct Read {
    #[prost(uint32, tag = "1")]
    pub secs: u32,
    #[prost(enumeration = "Technology", tag = "2")]
    pub technology: i32,
    #[prost(bool, tag = "3")]
    pub amiibo: bool,
    /// Requires Auto and zero secs. Scans until a tag is found, then finishes on removal.
    #[prost(bool, tag = "4")]
    pub watch_removal: bool,
}

/// Saves the last tag read; an empty name lets the engine name it after the tag.
#[derive(Clone, PartialEq, Message)]
pub struct Save {
    #[prost(string, tag = "1")]
    pub name: String,
}

/// Emulates a saved tag's UID, or an amiibo as saved, for `secs` (0: [`EMULATE_SECS`], at
/// most [`EMULATE_MAX_SECS`]). Returns at once; a Done follows when it ends.
#[derive(Clone, PartialEq, Message)]
pub struct Emulate {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint32, tag = "2")]
    pub secs: u32,
    /// When set, emulate this 4- or 7-byte NFC-A UID instead of opening a saved tag.
    #[prost(bytes = "vec", tag = "3")]
    pub uid: Vec<u8>,
    #[prost(bool, tag = "4")]
    pub blank: bool,
    #[prost(bool, tag = "5")]
    pub rotate: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct ReadSectors {
    /// Optional known six-byte MIFARE Classic key, most significant byte first.
    #[prost(uint64, optional, tag = "1")]
    pub key: Option<u64>,
    #[prost(uint32, tag = "2")]
    pub secs: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Write {
    #[prost(uint32, tag = "1")]
    pub secs: u32,
    #[prost(oneof = "WriteContent", tags = "2, 3, 4, 5")]
    pub content: Option<WriteContent>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum WriteContent {
    #[prost(string, tag = "2")]
    Url(String),
    #[prost(string, tag = "3")]
    Text(String),
    #[prost(message, tag = "4")]
    Wifi(WifiRecord),
    #[prost(string, tag = "5")]
    Saved(String),
}

#[derive(Clone, PartialEq, Message)]
pub struct WifiRecord {
    #[prost(string, tag = "1")]
    pub ssid: String,
    #[prost(string, tag = "2")]
    pub password: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Sectors {
    #[prost(uint32, tag = "1")]
    pub done: u32,
    #[prost(uint32, tag = "2")]
    pub total: u32,
    #[prost(uint32, tag = "3")]
    pub keys_found: u32,
    #[prost(uint32, tag = "4")]
    pub blocks: u32,
    #[prost(uint32, tag = "5")]
    pub total_blocks: u32,
}

/// Ends a read, write or emulation.
#[derive(Clone, PartialEq, Message)]
pub struct Stop {
    /// Cancel a sector read and return to its removal watch, if there was one.
    #[prost(bool, tag = "1")]
    pub resume_read: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct List {
    /// Exclude amiibo figures.
    #[prost(bool, tag = "1")]
    pub tags_only: bool,
}

/// A saved tag, or the last tag read when the name is empty.
#[derive(Clone, PartialEq, Message)]
pub struct Show {
    #[prost(string, tag = "1")]
    pub name: String,
    /// Return the structured details without the Flipper file.
    #[prost(bool, tag = "2")]
    pub details_only: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Delete {
    #[prost(string, tag = "1")]
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Job {
    None = 0,
    Reading = 1,
    Emulating = 2,
    ReadingSectors = 3,
    Writing = 4,
    BackingUp = 5,
}

#[derive(Clone, PartialEq, Message)]
pub struct Tag {
    /// e.g. "NTAG215".
    #[prost(string, tag = "1")]
    pub kind: String,
    /// Hex bytes, e.g. "04 44 61 62 D3 2A 81".
    #[prost(string, tag = "2")]
    pub uid: String,
    #[prost(uint32, tag = "3")]
    pub atqa: u32,
    #[prost(uint32, tag = "4")]
    pub sak: u32,
    /// User memory in bytes; 0 when unknown.
    #[prost(uint32, tag = "5")]
    pub memory: u32,
    /// The first NDEF record as text, e.g. a URL.
    #[prost(string, tag = "6")]
    pub ndef: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Emulation {
    #[prost(string, tag = "1")]
    pub name: String,
    /// A reader's field is on the antenna.
    #[prost(bool, tag = "2")]
    pub field: bool,
    #[prost(uint32, tag = "3")]
    pub selects: u32,
    #[prost(uint32, tag = "4")]
    pub reads: u32,
    #[prost(uint32, tag = "5")]
    pub writes: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct State {
    #[prost(enumeration = "Job", tag = "1")]
    pub job: i32,
    /// The last tag read.
    #[prost(message, optional, tag = "2")]
    pub tag: Option<Tag>,
    #[prost(message, optional, tag = "3")]
    pub emulation: Option<Emulation>,
    /// Why NFC does not work, when it does not.
    #[prost(string, tag = "4")]
    pub problem: String,
    #[prost(message, optional, tag = "5")]
    pub sectors: Option<Sectors>,
    #[prost(string, tag = "6")]
    pub backed_up: String,
}

/// Every reply: the state, and what a `List`, `Show` or `Save` answers.
#[derive(Clone, PartialEq, Message)]
pub struct Reply {
    #[prost(message, optional, tag = "1")]
    pub state: Option<State>,
    #[prost(oneof = "Answer", tags = "2, 3, 4")]
    pub answer: Option<Answer>,
    #[prost(message, optional, tag = "5")]
    pub details: Option<TagDetails>,
    #[prost(message, optional, tag = "6")]
    pub figures: Option<FigureList>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Figures {
    #[prost(string, tag = "1")]
    pub series: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct FigureName {
    #[prost(string, tag = "1")]
    pub name: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct FigureList {
    #[prost(message, repeated, tag = "1")]
    pub figures: Vec<Figure>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Figure {
    #[prost(string, tag = "1")]
    pub path: String,
    #[prost(string, tag = "2")]
    pub series: String,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(string, tag = "4")]
    pub kind: String,
    #[prost(string, tag = "5")]
    pub uid: String,
    #[prost(string, tag = "6")]
    pub id: String,
    #[prost(bool, tag = "7")]
    pub can_restore: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct TagDetails {
    #[prost(message, optional, tag = "1")]
    pub tag: Option<Tag>,
    #[prost(bool, tag = "2")]
    pub can_save: bool,
    #[prost(bool, tag = "3")]
    pub can_emulate: bool,
    #[prost(string, tag = "4")]
    pub saved_as: String,
    #[prost(string, tag = "5")]
    pub memory_unit: String,
    #[prost(message, repeated, tag = "6")]
    pub memory: Vec<MemoryRow>,
    #[prost(message, repeated, tag = "7")]
    pub records: Vec<NdefRecord>,
    #[prost(enumeration = "Originality", tag = "8")]
    pub originality: i32,
    #[prost(message, optional, tag = "9")]
    pub identification: Option<Identification>,
}

/// Additional fields returned by NFC-B, NFC-F and NFC-V discovery.
#[derive(Clone, PartialEq, Message)]
pub struct Identification {
    #[prost(bytes = "vec", tag = "1")]
    pub application_data: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub protocol_info: Vec<u8>,
    #[prost(bytes = "vec", tag = "3")]
    pub pmm: Vec<u8>,
    #[prost(uint32, optional, tag = "4")]
    pub dsfid: Option<u32>,
}

/// Result of checking a Type 2 tag's NXP originality signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Originality {
    Unavailable = 0,
    Unread = 1,
    NoMatchingKey = 2,
    Verified = 3,
}

#[derive(Clone, PartialEq, Message)]
pub struct MemoryRow {
    #[prost(uint32, tag = "1")]
    pub index: u32,
    /// Hex bytes, with ?? for unknown or masked bytes. Empty means unread.
    #[prost(string, tag = "2")]
    pub data: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct NdefRecord {
    #[prost(string, tag = "1")]
    pub label: String,
    #[prost(string, tag = "2")]
    pub kind: String,
    #[prost(uint32, tag = "3")]
    pub bytes: u32,
    #[prost(string, tag = "4")]
    pub content: String,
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
    #[prost(message, tag = "3")]
    Sectors(Sectors),
}

pub fn call(op: Op) -> Vec<u8> {
    Call { op: Some(op) }.encode_to_vec()
}

pub fn decode(call: &[u8]) -> Option<Op> {
    Call::decode(call).ok()?.op
}

pub fn needs_control(call: &[u8]) -> bool {
    !matches!(decode(call), Some(Op::Get(_) | Op::List(_) | Op::Show(_) | Op::Figures(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

pub fn reply(state: State, answer: Option<Answer>) -> Vec<u8> {
    Reply { state: Some(state), answer, ..Reply::default() }.encode_to_vec()
}

/// One line: kind, UID, ATQA and SAK, memory, NDEF.
pub fn details_reply(state: State, answer: Option<Answer>, details: TagDetails) -> Vec<u8> {
    Reply { state: Some(state), answer, details: Some(details), ..Reply::default() }.encode_to_vec()
}

pub fn figure_reply(state: State, figures: Vec<Figure>) -> Vec<u8> {
    Reply { state: Some(state), figures: Some(FigureList { figures }), ..Reply::default() }.encode_to_vec()
}

pub fn describe_tag(t: &Tag) -> String {
    let mut words = vec![format!("{} {} (ATQA {:04X}, SAK {:02X})", t.kind, t.uid, t.atqa, t.sak)];
    if t.memory > 0 {
        words.push(format!("{} bytes", t.memory));
    }
    if !t.ndef.is_empty() {
        words.push(format!("NDEF {}", t.ndef));
    }
    words.join(", ")
}

fn describe(s: &State) -> String {
    let mut lines = vec![match (s.job(), &s.emulation) {
        (Job::None, _) => "idle".to_string(),
        (Job::Reading, _) => "reading…".into(),
        (Job::ReadingSectors, _) => s.sectors.as_ref().map_or_else(|| "reading sectors…".into(), sectors_text),
        (Job::Writing, _) => "waiting to write and verify…".into(),
        (Job::BackingUp, _) => "waiting for an amiibo…".into(),
        (Job::Emulating, Some(e)) => format!(
            "emulating {}: field {}, {} selects, {} reads, {} writes",
            e.name,
            if e.field { "on" } else { "off" },
            e.selects,
            e.reads,
            e.writes
        ),
        (Job::Emulating, None) => "emulating".into(),
    }];
    if let Some(t) = &s.tag {
        lines.push(format!("last tag: {}", describe_tag(t)));
    }
    if !s.problem.is_empty() {
        lines.push(s.problem.clone());
    }
    if !s.backed_up.is_empty() {
        lines.push(format!("backup: {}", s.backed_up));
    }
    lines.join("\n")
}

fn sectors_text(sectors: &Sectors) -> String {
    format!("sectors {}/{}, {} opened, {}/{} blocks", sectors.done, sectors.total, sectors.keys_found, sectors.blocks, sectors.total_blocks)
}

pub fn classic_key(text: &str) -> Option<u64> {
    (text.len() == 12 && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(text).and_then(|s| u64::from_str_radix(s, 16).ok())
}

fn done_text(d: &Done) -> Result<String, String> {
    if !d.error.is_empty() {
        return Err(d.error.clone());
    }
    Ok(match d.job() {
        Job::Reading => format!("read {}", d.summary),
        _ => d.summary.clone(),
    })
}

fn secs(word: &str, max: u32) -> Result<u32, String> {
    word.parse().ok().filter(|s| (1..=max).contains(s)).ok_or_else(|| format!("not 1 to {max} seconds: {word}"))
}

fn technology(word: &str) -> Option<Technology> {
    Some(match word {
        "auto" => Technology::Auto,
        "a" => Technology::A,
        "b" => Technology::B,
        "f" => Technology::F,
        "v" => Technology::V,
        _ => return None,
    })
}

pub fn parse_uid(text: &str) -> Option<Vec<u8>> {
    let digits: String = text.split_ascii_whitespace().collect();
    if !matches!(digits.len(), 8 | 14) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..digits.len()).step_by(2).map(|i| u8::from_str_radix(&digits[i..i + 2], 16).ok()).collect()
}

pub struct Text;

impl super::TextApi for Text {
    fn engine(&self) -> &'static str {
        NAME
    }

    fn parse(&self, text: &str) -> Result<Vec<u8>, String> {
        let w = super::words(text)?;
        let w: Vec<&str> = w.iter().map(String::as_str).collect();
        let read = |secs, tech: Technology| Op::Read(Read { secs, technology: tech as i32, ..Read::default() });
        let op = match w.as_slice() {
            ["get"] => Op::Get(Get {}),
            ["read"] => read(0, Technology::A),
            ["read", s] => match technology(s) {
                Some(t) => read(0, t),
                None => read(secs(s, TEXT_READ_MAX_SECS)?, Technology::A),
            },
            ["read", s, t] => read(secs(s, TEXT_READ_MAX_SECS)?, technology(t).ok_or_else(|| format!("not auto, a, b, f or v: {t}"))?),
            ["read-amiibo" ] => Op::Read(Read { amiibo: true, ..Read::default() }),
            ["read-amiibo", s] => Op::Read(Read { amiibo: true, secs: secs(s, TEXT_READ_MAX_SECS)?, ..Read::default() }),
            ["figures"] => Op::Figures(Figures::default()),
            ["figures", series] => Op::Figures(Figures { series: (*series).into() }),
            ["new-id", name] => Op::NewId(FigureName { name: (*name).into() }),
            ["restore", name] => Op::Restore(FigureName { name: (*name).into() }),
            ["emulate-figure", name, mode, rest @ ..] if rest.len() <= 1 => {
                let (blank, rotate) = match *mode {
                    "saved" => (false, false),
                    "blank" => (true, false),
                    "rotate" => (true, true),
                    _ => return Err("expected saved, blank or rotate".into()),
                };
                let secs = rest.first().map(|s| secs(s, EMULATE_MAX_SECS)).transpose()?.unwrap_or(0);
                Op::Emulate(Emulate { name: (*name).into(), secs, blank, rotate, ..Emulate::default() })
            }
            ["read-sectors", rest @ ..] if rest.len() <= 2 => Op::ReadSectors(ReadSectors {
                secs: rest.first().map(|s| secs(s, TEXT_READ_MAX_SECS)).transpose()?.unwrap_or(0),
                key: rest.get(1).map(|s| classic_key(s).ok_or("expected a 12-digit hex Classic key")).transpose()?,
            }),
            ["write", kind, value, rest @ ..] if rest.len() <= 1 => {
                let content = match *kind {
                    "url" => WriteContent::Url((*value).into()),
                    "text" => WriteContent::Text((*value).into()),
                    "wifi" => WriteContent::Wifi(WifiRecord { ssid: (*value).into(), password: String::new() }),
                    "saved" => WriteContent::Saved((*value).into()),
                    _ => return Err("write expects url, text, wifi or saved".into()),
                };
                Op::Write(Write { secs: rest.first().map(|s| secs(s, TEXT_READ_MAX_SECS)).transpose()?.unwrap_or(0), content: Some(content) })
            }
            ["save"] => Op::Save(Save::default()),
            ["save", name] => Op::Save(Save { name: name.to_string() }),
            ["emulate", name] => Op::Emulate(Emulate { name: name.to_string(), ..Emulate::default() }),
            ["emulate", name, s] => Op::Emulate(Emulate { name: name.to_string(), secs: secs(s, EMULATE_MAX_SECS)?, ..Emulate::default() }),
            ["emulate-uid", uid] | ["emulate-uid", uid, _] => {
                let uid = parse_uid(uid).ok_or("UID must be 4 or 7 hex bytes")?;
                let secs = w.get(2).map(|s| secs(s, EMULATE_MAX_SECS)).transpose()?.unwrap_or(0);
                Op::Emulate(Emulate { secs, uid, ..Emulate::default() })
            }
            ["stop"] => Op::Stop(Stop::default()),
            ["list"] => Op::List(List::default()),
            ["list", "tags"] => Op::List(List { tags_only: true }),
            ["show"] => Op::Show(Show { name: String::new(), details_only: true }),
            ["show", name] => Op::Show(Show { name: name.to_string(), details_only: false }),
            ["delete", name] => Op::Delete(Delete { name: name.to_string() }),
            ["rename", name, to] => Op::Rename(Rename { name: name.to_string(), to: to.to_string() }),
            ["put", name, rest @ ..] => Op::Put(Put::parse(name, rest)?),
            _ => return Err(format!("nfc: {}", self.usage())),
        };
        Ok(call(op))
    }

    fn needs_control(&self, call: &[u8]) -> bool {
        needs_control(call)
    }

    fn input(&self, data: &[u8], input: String) -> Option<Vec<u8>> {
        match decode(data)? {
            Op::Put(put) => Some(call(Op::Put(Put { text: input, ..put }))),
            Op::Write(mut write) => match write.content.as_mut()? {
                WriteContent::Wifi(wifi) => {
                    wifi.password = input.strip_suffix("\r\n").or_else(|| input.strip_suffix('\n')).unwrap_or(&input).into();
                    Some(call(Op::Write(write)))
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn reply(&self, data: &[u8]) -> String {
        let Ok(r) = Reply::decode(data) else { return "undecodable reply".into() };
        match (r.answer, r.details, r.figures) {
            (Some(answer), _, _) => super::files::text(answer, "no tags"),
            (None, Some(details), _) => details.tag.as_ref().map(describe_tag).unwrap_or_else(|| "no tag".into()),
            (None, None, Some(list)) => list.figures.iter().map(|f| format!("{} · {} · {}", f.path, f.kind, f.uid)).collect::<Vec<_>>().join("\n"),
            (None, None, None) => describe(&r.state.unwrap_or_default()),
        }
    }

    fn event(&self, data: &[u8]) -> String {
        match Event::decode(data).map(|e| e.happened) {
            Ok(Some(Happened::State(s))) => describe(&s),
            Ok(Some(Happened::Done(d))) => done_text(&d).unwrap_or_else(|e| format!("failed: {e}")),
            Ok(Some(Happened::Sectors(s))) => sectors_text(&s),
            Ok(None) => "empty event".into(),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn pending(&self, call: &[u8], reply: &[u8]) -> bool {
        job_of(decode(call)).is_some_and(|job| Reply::decode(reply).is_ok_and(|r| r.state.is_some_and(|s| s.job() == job)))
    }

    fn finished(&self, call: &[u8], event: &[u8]) -> Option<Result<String, String>> {
        let job = job_of(decode(call))?;
        let Happened::Done(d) = Event::decode(event).ok()?.happened? else { return None };
        (d.job() == job).then(|| done_text(&d))
    }

    fn usage(&self) -> &'static str {
        "get | read [SECS] [auto|a|b|f|v] | read-sectors [SECS] [KEY] | write url|text|wifi|saved VALUE [SECS] (Wi-Fi password on stdin) | save [NAME] | emulate NAME [SECS] | emulate-uid UID [SECS] | read-amiibo [SECS] | figures [SERIES] | emulate-figure NAME saved|blank|rotate [SECS] | new-id NAME | restore NAME | stop | list [tags] | show [NAME] | delete NAME | rename NAME TO | put NAME [replace] < FILE"
    }
}

fn job_of(op: Option<Op>) -> Option<Job> {
    match op {
        Some(Op::Read(r)) if r.amiibo => Some(Job::BackingUp),
        Some(Op::Read(_)) => Some(Job::Reading),
        Some(Op::ReadSectors(_)) => Some(Job::ReadingSectors),
        Some(Op::Write(_)) => Some(Job::Writing),
        _ => None,
    }
}
