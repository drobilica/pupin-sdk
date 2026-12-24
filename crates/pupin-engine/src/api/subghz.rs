//! The `subghz` engine's API: scan a band and save what is heard, send a saved signal, and the
//! saved signals. Signals are Flipper `.sub` files, named without the extension.

use super::files::{Answer, Put, Rename};
use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "subghz";
mod buttons;
pub use buttons::remote_button;
/// The channel a scan listens around when the call gives none: 433.92 MHz.
pub const SCAN_KHZ: u32 = 433_920;
pub const FILTERS: [&str;5]=["","Princeton","CAME","Nice FLO","RAW"];
pub const FLOORS: [i32;6]=[0,-95,-85,-75,-65,-55];

pub fn filter_name(name:&str)->Option<&'static str>{
    match name.to_ascii_lowercase().as_str(){
        "all"=>Some(""),
        "ev1527"=>Some("Princeton"),
        "nice-flo"=>Some("Nice FLO"),
        _=>FILTERS.iter().copied().find(|s|s.eq_ignore_ascii_case(name))
    }
}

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
    #[prost(oneof = "Op", tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26")]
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
    #[prost(message, tag = "11")]
    Save(Save),
    #[prost(message, tag = "12")]
    Record(Record),
    #[prost(message, tag = "13")]
    Spectrum(Scope),
    #[prost(message, tag = "14")]
    Find(Scope),
    #[prost(message, tag = "15")]
    Listen(Listen),
    #[prost(message, tag = "16")]
    Protocols(Protocols),
    #[prost(message, tag = "17")]
    Add(Add),
    #[prost(message, tag = "18")]
    Assign(Assign),
    #[prost(message, tag = "19")]
    RenameRemote(Rename),
    #[prost(message, tag = "20")]
    PutRemote(Put),
    #[prost(message, tag = "21")]
    History(History),
    #[prost(message, tag = "22")]
    Annotate(Annotation),
    #[prost(message, tag = "23")]
    Restore(Restore),
    #[prost(message, tag = "24")]
    Layout(Layout),
    #[prost(message, tag="25")]
    Edit(Edit),
    #[prost(message,tag="26")]
    ReviewMotion(ReviewMotion),
}

#[derive(Clone,PartialEq,Message)]
pub struct ReviewMotion{
    #[prost(string,tag="1")]
    pub name:String,
    #[prost(uint64,tag="2")]
    pub revision:u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Edit {
    #[prost(message,optional,tag="1")]
    pub assign:Option<Assign>,
    #[prost(uint64,tag="2")]
    pub revision:u64,
    #[prost(uint64,tag="3")]
    pub job:u64,
    #[prost(uint64,tag="4")]
    pub hit:u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Layout {
    #[prost(string, tag="1")]
    pub name:String,
    #[prost(uint32, tag="2")]
    pub expected:u32,
    #[prost(uint32, tag="3")]
    pub icon:u32,
    #[prost(uint64, tag="4")]
    pub revision:u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Restore {
    #[prost(uint64, tag="1")]
    pub revision: u64,
    #[prost(string, tag="2")]
    pub name: String,
    #[prost(string, tag="3")]
    pub text: String,
    #[prost(bool, tag="4")]
    pub remote: bool,
    #[prost(message, optional, tag="5")]
    pub annotation: Option<Annotation>,
    #[prost(bool, tag="6")]
    pub preview: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Annotation {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub note: String,
    #[prost(bool, tag = "3")]
    pub favorite: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct History {
    #[prost(uint64, tag = "1")]
    pub session: u64,
    #[prost(uint32, tag = "2")]
    pub offset: u32,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(bool, tag = "4")]
    pub waveform: bool,
    #[prost(bool, tag = "5")]
    pub favorites: bool,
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
    #[prost(bool, tag = "5")]
    pub manual: bool,
    #[prost(bool, tag = "6")]
    pub group: bool,
    #[prost(bool, tag = "7")]
    pub new_job: bool,
    #[prost(bool, tag = "8")]
    pub background: bool,
    #[prost(sint32, optional, tag = "9")]
    pub minimum_dbm: Option<i32>,
    #[prost(string, tag = "10")]
    pub protocol: String,
    /// A renewal may only extend that existing job.
    #[prost(uint64,tag="11")]
    pub renew_job:u64,
    /// Settings already resolved by an existing scan during a mode switch.
    #[prost(bool,tag="12")]
    pub resolved:bool,
    /// Explicitly skip automatic remote creation during Scan & save.
    #[prost(bool, tag = "13")]
    pub ungrouped: bool,
}

/// Sends a saved signal `repeats` times (0: the protocol's own count; at most
/// [`SEND_MAX_REPEATS`]).
#[derive(Clone, PartialEq, Message)]
pub struct Send {
    #[prost(uint64,tag="7")]
    pub motion_review:u64,
    #[prost(uint64,tag="6")]
    pub library_revision:u64,
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint32, tag = "2")]
    pub repeats: u32,
    #[prost(bool, tag = "3")]
    pub hold: bool,
    #[prost(bool, tag = "4")]
    pub renew: bool,
    #[prost(uint64, tag = "5")]
    pub job_id: u64,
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
    #[prost(string,optional,tag="6")]
    pub protocol:Option<String>,
    /// Zero resets the additional RSSI threshold.
    #[prost(sint32,optional,tag="7")]
    pub minimum_dbm:Option<i32>,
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
    #[prost(string,tag="6")]
    pub protocol:String,
    #[prost(sint32,tag="7")]
    pub minimum_dbm:i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Save {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    #[prost(string, tag = "2")]
    pub name: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Record {
    #[prost(uint32, tag = "1")]
    pub khz: u32,
    #[prost(uint32, tag = "2")]
    pub secs: u32,
    #[prost(string, tag = "3")]
    pub preset: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Scope {
    #[prost(uint64,tag="3")]
    pub renew_job: u64,
    #[prost(uint32, tag = "1")]
    pub khz: u32,
    #[prost(uint32, tag = "2")]
    pub secs: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
pub enum SensorKind {
    Weather = 0,
    Tires = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Enumeration)]
pub enum TireModem {
    Fsk = 0,
    FskSlow = 1,
    Ook = 2,
}

#[derive(Clone, PartialEq, Message)]
pub struct Listen {
    #[prost(uint32, tag = "1")]
    pub khz: u32,
    #[prost(uint32, tag = "2")]
    pub secs: u32,
    #[prost(enumeration = "SensorKind", tag = "3")]
    pub kind: i32,
    #[prost(enumeration = "TireModem", tag = "4")]
    pub modem: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Recording {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    #[prost(uint32, tag = "2")]
    pub khz: u32,
    #[prost(uint32, tag = "3")]
    pub pulses: u32,
    #[prost(uint32, tag = "4")]
    pub micros: u32,
    #[prost(sint32, optional, tag = "5")]
    pub dbm: Option<i32>,
    #[prost(string, tag = "6")]
    pub preset: String,
    /// Latest signed pulse durations in microseconds, at most 96.
    #[prost(sint32, repeated, tag = "7")]
    pub preview: Vec<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Levels {
    #[prost(uint32, tag = "1")]
    pub start_hz: u32,
    #[prost(uint32, tag = "2")]
    pub step_hz: u32,
    #[prost(sint32, repeated, tag = "3")]
    pub dbm: Vec<i32>,
    #[prost(message, optional, tag = "4")]
    pub peak: Option<Peak>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Peak {
    #[prost(uint32, tag = "1")]
    pub khz: u32,
    #[prost(sint32, tag = "2")]
    pub dbm: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Sensor {
    #[prost(string, tag = "1")]
    pub model: String,
    #[prost(string, tag = "2")]
    pub id: String,
    #[prost(uint32, optional, tag = "3")]
    pub channel: Option<u32>,
    #[prost(uint32, tag = "4")]
    pub khz: u32,
    #[prost(uint32, tag = "5")]
    pub count: u32,
    #[prost(sint32, optional, tag = "6")]
    pub dbm: Option<i32>,
    #[prost(message, repeated, tag = "7")]
    pub readings: Vec<Reading>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Reading {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub value: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Signal {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub protocol: String,
    #[prost(string, tag = "3")]
    pub key: String,
    #[prost(string, tag = "4")]
    pub preset: String,
    #[prost(uint32, tag = "5")]
    pub khz: u32,
    #[prost(uint32, tag = "6")]
    pub bits: u32,
    #[prost(bool, tag = "7")]
    pub sendable: bool,
    #[prost(string, tag = "8")]
    pub problem: String,
    /// Last file modification in the device's local time, if available.
    #[prost(string, tag = "9")]
    pub modified: String,
    #[prost(uint64, tag = "10")]
    pub bytes: u64,
    #[prost(string,repeated,tag="11")]
    pub related:Vec<String>,
    #[prost(string,tag="12")]
    pub analysis: String,
    #[prost(message,optional,tag="13")]
    pub tx_plan:Option<TxPlan>,
}

#[derive(Clone, PartialEq, Message)]
pub struct TxPlan {
    #[prost(uint32,tag="1")]
    pub pulses:u32,
    #[prost(uint32,tag="2")]
    pub repeats:u32,
    #[prost(uint64,tag="3")]
    pub duration_us:u64,
    #[prost(bool,tag="4")]
    pub motion:bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Protocols {}

#[derive(Clone, PartialEq, Message)]
pub struct Protocol {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint32, tag = "2")]
    pub bits: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Add {
    #[prost(string, tag = "1")]
    pub protocol: String,
    #[prost(string, tag = "2")]
    pub key: String,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(uint32, tag = "4")]
    pub khz: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Assign {
    #[prost(string, tag = "1")]
    pub remote: String,
    #[prost(string, tag = "2")]
    pub signal: String,
    #[prost(string, tag = "3")]
    pub label: String,
    #[prost(uint32, tag = "4")]
    pub slot: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Remote {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(message, repeated, tag = "2")]
    pub slots: Vec<Slot>,
    #[prost(uint32,tag="3")]
    pub expected:u32,
    #[prost(uint32,tag="4")]
    pub icon:u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Slot {
    #[prost(uint32, tag = "1")]
    pub index: u32,
    #[prost(string, tag = "2")]
    pub signal: String,
    #[prost(string, tag = "3")]
    pub label: String,
    /// Display hint on detailed remote reads only. Empty on older hosts.
    #[prost(string, tag = "4")]
    pub protocol: String,
    #[prost(bool, tag = "5")]
    pub unavailable: bool,
}

/// Stops the active job.
#[derive(Clone, PartialEq, Message)]
pub struct Stop {
    /// When set, stop only the job with this ID.
    #[prost(uint64, tag = "1")]
    pub job_id: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct List {
    #[prost(bool, tag = "1")]
    pub remotes: bool,
}

/// A saved signal's file.
#[derive(Clone, PartialEq, Message)]
pub struct Show {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(bool, tag = "2")]
    pub remotes: bool,
    #[prost(bool, tag = "3")]
    pub details_only: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Delete {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(bool, tag = "2")]
    pub remotes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Job {
    None = 0,
    Scanning = 1,
    Sending = 2,
    Recording = 3,
    Spectrum = 4,
    Finding = 5,
    Listening = 6,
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
    #[prost(uint64, tag = "9")]
    pub id: u64,
    #[prost(string, tag = "10")]
    pub remote: String,
    /// Seconds from the start of this scan to the first reception.
    #[prost(uint64, tag = "11")]
    pub first_secs: u64,
    #[prost(uint64, tag = "12")]
    pub last_secs: u64,
    #[prost(sint32, optional, tag = "13")]
    pub weakest: Option<i32>,
    #[prost(sint32, optional, tag = "14")]
    pub strongest: Option<i32>,
    #[prost(uint32, tag = "15")]
    pub matching_frames: u32,
    #[prost(string,tag="16")]
    pub possible_family:String,
    #[prost(uint32,tag="17")]
    pub framed_count:u32,
    #[prost(uint32,tag="18")]
    pub expected_bits:u32,
}

#[derive(Clone, Copy, PartialEq, Message)]
pub struct ScanStats {
    #[prost(uint64, tag = "1")]
    pub elapsed_secs: u64,
    #[prost(bool, tag = "8")]
    pub background: bool,
    #[prost(bool, tag = "9")]
    pub group: bool,
    #[prost(uint64, tag = "10")]
    pub session: u64,
    #[prost(uint64, tag = "2")]
    pub bursts: u64,
    #[prost(uint64, tag = "3")]
    pub weak: u64,
    #[prost(uint64, tag = "4")]
    pub unknown: u64,
    /// Files created by this scan, including entries beyond HEARD_MAX.
    #[prost(uint64, tag = "5")]
    pub saved: u64,
    #[prost(uint64, tag = "6")]
    pub known: u64,
    /// Current receiver sample, independent of each signal's capture strength.
    #[prost(sint32, optional, tag = "7")]
    pub rssi: Option<i32>,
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
    #[prost(message, optional, boxed, tag = "10")]
    pub settings: Option<Box<Settings>>,
    #[prost(message, optional, tag = "11")]
    pub recorded: Option<Recording>,
    #[prost(message, optional, tag = "12")]
    pub levels: Option<Levels>,
    #[prost(message, optional, tag = "13")]
    pub peak: Option<Peak>,
    #[prost(message, repeated, tag = "14")]
    pub sensors: Vec<Sensor>,
    #[prost(uint64, tag = "15")]
    pub job_id: u64,
    #[prost(message, optional, boxed, tag = "16")]
    pub scan_stats: Option<Box<ScanStats>>,
    /// Active scan options, distinct from the defaults for the next scan.
    #[prost(message,optional,boxed,tag="17")]
    pub active_scan:Option<Box<Scan>>,
    #[prost(uint64,tag="18")]
    pub library_revision:u64,
}

/// Every reply: the state, and what a `List` or `Show` answers.
#[derive(Clone, PartialEq, Message)]
pub struct Reply {
    #[prost(message, optional, tag = "1")]
    pub state: Option<State>,
    #[prost(oneof = "Answer", tags = "2, 3, 4")]
    pub answer: Option<Answer>,
    #[prost(message, optional, tag = "5")]
    pub signal: Option<Signal>,
    #[prost(message, optional, tag = "6")]
    pub remote: Option<Remote>,
    #[prost(message, repeated, tag = "7")]
    pub protocols: Vec<Protocol>,
    #[prost(message, optional, tag = "8")]
    pub annotation: Option<Annotation>,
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
    #[prost(oneof = "Happened", tags = "1, 2, 3, 4, 5, 6")]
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
    #[prost(message, tag = "4")]
    Levels(Levels),
    #[prost(message, tag = "5")]
    Peak(Peak),
    #[prost(message, tag = "6")]
    Sensor(Sensor),
}

pub fn call(op: Op) -> Vec<u8> {
    Call { op: Some(op) }.encode_to_vec()
}

pub fn decode(call: &[u8]) -> Option<Op> {
    Call::decode(call).ok()?.op
}

pub fn needs_control(call: &[u8]) -> bool {
    !matches!(decode(call), Some(Op::Get(_) | Op::History(_) | Op::List(_) | Op::Show(_) | Op::Protocols(_)))
}

pub fn event(happened: Happened) -> Vec<u8> {
    Event { happened: Some(happened) }.encode_to_vec()
}

pub fn decode_reply(data: &[u8]) -> Option<Reply> {
    Reply::decode(data).ok()
}

pub fn reply(state: State, answer: Option<Answer>) -> Vec<u8> {
    Reply { state: Some(state), answer, ..Reply::default() }.encode_to_vec()
}

pub fn reply_with(state: State, reply: Reply) -> Vec<u8> {
    Reply { state: Some(state), ..reply }.encode_to_vec()
}

pub fn mhz(khz: u32) -> String {
    format!("{}.{:02} MHz", khz / 1000, khz % 1000 / 10)
}

pub fn describe_heard(h: &Heard) -> String {
    let mut words = vec![h.proto.clone(), h.key.clone(), mhz(h.khz), h.preset.clone()];
    if !h.possible_family.is_empty(){words.push(format!("possible {} ({} bits, {} complete frames, receive only)",h.possible_family,h.expected_bits,h.framed_count));}
    words.extend(h.dbm.map(|d| format!("{d} dBm")));
    if h.count > 1 {
        words.push(format!("×{}", h.count));
    }
    words.retain(|w| !w.is_empty());
    if h.name.is_empty() && h.id != 0 {
        return format!("{}, capture {}", words.join(" "), h.id);
    }
    format!("{}, {}: {}", words.join(" "), if h.known { "known" } else { "new" }, h.name)
}

fn set(what: &str, value: &str) -> Result<Set, String> {
    let mut set = Set::default();
    match what {
        "region" => set.region = Some(value.to_uppercase()),
        "khz" => set.khz = Some(value.parse().map_err(|_| format!("not kHz: {value}"))?),
        "preset" => set.preset = Some(value.to_uppercase()),
        "power" => set.tx_power = Some(value.parse().map_err(|_| format!("not dBm: {value}"))?),
        "protocol" => set.protocol=Some(filter_name(value).ok_or("expected all, Princeton, EV1527, CAME, Nice-FLO or RAW")?.into()),
        "rssi" => set.minimum_dbm=Some(if value=="auto"{0}else{value.parse::<i32>().ok().filter(|v|FLOORS.contains(v)).ok_or("expected auto or -95/-85/-75/-65/-55")?}),
        "raw" => set.keep_raw = Some(match value {
            "on" => true,
            "off" => false,
            _ => return Err(format!("raw on or off, not {value}")),
        }),
        _ => return Err(format!("set region, khz, preset, power, protocol, rssi or raw, not {what}")),
    }
    Ok(set)
}

pub fn describe_settings(s: &Settings) -> String {
    let mut text=format!("{} {}, {:+} dBm, region {}, RAW {}", mhz(s.khz), s.preset, s.tx_power, s.region, if s.keep_raw { "kept" } else { "not kept" });
    if !s.protocol.is_empty(){text+=&format!(", {}",s.protocol);}
    if s.minimum_dbm!=0{text+=&format!(", minimum {} dBm",s.minimum_dbm);}
    text
}

fn describe(s: &State) -> String {
    let mut lines = vec![match s.job() {
        Job::None => format!("idle, region {}", s.region),
        Job::Scanning if s.scan_stats.as_ref().is_some_and(|x|x.background) => format!("scanning {} {} in background, {} heard",mhz(s.khz),s.preset,s.heard.len()),
        Job::Scanning => format!(
            "scanning {} {}{}, {} s left, {} heard",
            mhz(s.khz),
            s.preset,
            if s.sweep { " (sweep)" } else { "" },
            s.secs_left,
            s.heard.len()
        ),
        Job::Sending => format!("sending {}…", s.sending),
        Job::Recording => format!("recording RAW at {}", mhz(s.khz)),
        Job::Spectrum => format!("spectrum at {}", mhz(s.khz)),
        Job::Finding => format!("finding frequency at {}", mhz(s.khz)),
        Job::Listening => format!("listening for sensors at {}", mhz(s.khz)),
    }];
    if s.job()!=Job::None && s.job_id!=0 {lines.push(format!("job {}",s.job_id));}
    if let Some(scan)=&s.active_scan{
        let protocol=if scan.protocol.is_empty(){"all"}else{&scan.protocol};
        let floor=scan.minimum_dbm.map_or("auto".into(),|v|format!("{v} dBm"));
        lines.push(format!("active: {protocol}, minimum {floor}, RAW {}, group {}",scan.keep_raw,scan.group));
    }
    lines.extend(s.heard.iter().map(|h| format!("  {}", describe_heard(h))));
    if let Some(recorded) = &s.recorded {
        lines.push(format!("recording {}: {} pulses", recorded.id, recorded.pulses));
    }
    if let Some(peak) = &s.peak {
        lines.push(format!("peak {} {} dBm", mhz(peak.khz), peak.dbm));
    }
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
            "background" => scan.background = true,
            "fixed" => scan.fixed = true,
            "raw" => scan.keep_raw = true,
            "manual" => scan.manual = true,
            "group" => scan.group = true,
            "ungrouped" => scan.ungrouped = true,
            n => numbers.push(n),
        }
    }
    match numbers.as_slice() {
        [] => {}
        [secs] => scan.secs = number(secs, TEXT_SCAN_MAX_SECS, "seconds")?,
        [secs, khz] => (scan.secs, scan.khz) = (number(secs, TEXT_SCAN_MAX_SECS, "seconds")?, number(khz, 1_000_000, "kHz")?),
        _ => return Err("scan [SECS] [KHZ] [fixed] [raw] [manual] [group|ungrouped]".into()),
    }
    if scan.group && scan.ungrouped { return Err("choose group or ungrouped".into()); }
    scan.group |= scan.background && !scan.ungrouped;
    Ok(scan)
}

/// Bind an interactive Stop to the job reported by the engine on this connection.
pub fn stop_current(snapshot:&[u8])->Result<Option<Vec<u8>>,String>{
    let s=Reply::decode(snapshot).ok().and_then(|r|r.state).ok_or("missing radio state")?;
    if s.job()==Job::None{return Ok(None)}
    if s.job_id==0{return Err("radio has no job ID".into())}
    Ok(Some(call(Op::Stop(Stop{job_id:s.job_id}))))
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
            ["history"] => Op::History(History::default()),
            ["history", id] => Op::History(History {session: id.parse().map_err(|_| "expected session number")?, ..Default::default()}),
            ["get"] => Op::Get(Get {}),
            ["scan", rest @ ..] => Op::Scan(scan(rest)?),
            ["send", name] => Op::Send(Send { name: (*name).into(), ..Send::default() }),
            ["send", name, "hold"] => Op::Send(Send { name: (*name).into(), hold: true, ..Send::default() }),
            ["send", name, n] => Op::Send(Send { name: name.to_string(), repeats: number(n, SEND_MAX_REPEATS, "repeats")?, ..Send::default() }),
            ["stop"] => Op::Stop(Stop::default()),
            ["stop",id] => Op::Stop(Stop{job_id:id.parse().ok().filter(|i|*i!=0).ok_or("expected nonzero job ID")?}),
            ["list"] => Op::List(List::default()),
            ["list", "remotes"] => Op::List(List { remotes: true }),
            ["show-remote", name] => Op::Show(Show { name: (*name).into(), remotes: true, details_only: false }),
            ["delete-remote", name] => Op::Delete(Delete { name: (*name).into(), remotes: true }),
            ["rename-remote", name, to] => Op::RenameRemote(Rename { name: (*name).into(), to: (*to).into() }),
            ["put-remote", name, rest @ ..] => Op::PutRemote(Put::parse(name, rest)?),
            ["save", id] | ["save", id, _] => Op::Save(Save { id: id.parse().map_err(|_| "invalid capture ID")?, name: w.get(2).copied().unwrap_or("").into() }),
            [job @ ("record" | "spectrum" | "find"), rest @ ..] if rest.len() <= 2 => {
                let scope = text_scope(rest)?;
                match *job {
                    "record" => Op::Record(Record { khz: scope.khz, secs: scope.secs, preset: String::new() }),
                    "spectrum" => Op::Spectrum(scope),
                    _ => Op::Find(scope),
                }
            }
            ["listen", kind, rest @ ..] if rest.len() <= 3 => {
                let kind = match *kind {
                    "weather" => SensorKind::Weather, "tires" => SensorKind::Tires,
                    _ => return Err("listen weather or tires".into()),
                };
                let scope = text_scope(&rest[..rest.len().min(2)])?;
                let modem = match rest.get(2).copied().unwrap_or("fsk") {
                    "fsk" => TireModem::Fsk, "slow" => TireModem::FskSlow, "ook" => TireModem::Ook,
                    _ => return Err("expected fsk, slow or ook".into()),
                };
                Op::Listen(Listen { khz: scope.khz, secs: scope.secs, kind: kind as i32, modem: modem as i32 })
            }
            ["protocols"] => Op::Protocols(Protocols {}),
            ["add", protocol, key, khz, name] => Op::Add(Add { protocol: (*protocol).into(), key: (*key).into(), khz: number(khz, 1_000_000, "kHz")?, name: (*name).into() }),
            ["assign", remote, slot, signal] | ["assign", remote, slot, signal, _] => Op::Assign(Assign {
                remote: (*remote).into(), slot: number(slot, u32::MAX, "slot")?.checked_sub(1).ok_or("slot must be positive")?, signal: (*signal).into(), label: w.get(4).copied().unwrap_or("").into(),
            }),
            ["plan", name] => Op::Show(Show {name:(*name).into(),details_only:true,..Default::default()}),
            ["show", name] => Op::Show(Show { name: (*name).into(), ..Show::default() }),
            ["delete", name] => Op::Delete(Delete { name: (*name).into(), ..Delete::default() }),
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
            Op::PutRemote(put) => Some(call(Op::PutRemote(Put { text: input, ..put }))),
            _ => None,
        }
    }

    fn reply(&self, data: &[u8]) -> String {
        let Ok(r) = Reply::decode(data) else { return "undecodable reply".into() };
        if let Some(s)=r.signal{
            let title=format!("{} · {} · {}",s.protocol,mhz(s.khz),s.preset);
            return match s.tx_plan {
                Some(p)=>format!("{title}\nPlanned burst: {} pulses x {}, {} us{}",p.pulses,p.repeats,p.duration_us,if p.motion{" · motor confirmation required"}else{""}),
                None if !s.problem.is_empty()=>format!("{title}\n{}",s.problem),
                None=>format!("{title}\nPreview unavailable on this radio version"),
            }
        }
        if !r.protocols.is_empty() {
            return r.protocols.iter().map(|p| format!("{} {} bits", p.name, p.bits)).collect::<Vec<_>>().join("\n");
        }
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
            Ok(Some(Happened::Levels(l))) => format!("{} bins from {} Hz", l.dbm.len(), l.start_hz),
            Ok(Some(Happened::Peak(p))) => format!("peak {} {} dBm", mhz(p.khz), p.dbm),
            Ok(Some(Happened::Sensor(s))) => format!("{} {} {}", s.model, s.id, s.readings.iter().map(|r| format!("{} {}", r.name, r.value)).collect::<Vec<_>>().join(", ")),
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
        "get | history [ID] | scan [background] [SECS] [KHZ] [fixed] [raw] [manual] [group|ungrouped] | send NAME [REPEATS|hold] | save ID [NAME] | record|spectrum|find [SECS] [KHZ] | listen weather|tires [SECS] [KHZ] [fsk|slow|ook] | protocols | add PROTO KEY KHZ NAME | assign REMOTE SLOT SIGNAL [LABEL] | stop [JOB_ID] | list | plan NAME | show NAME | delete NAME | rename NAME TO | put NAME [replace] < FILE | set region EU|US | set khz KHZ | set preset NAME | set power DBM | set raw on|off | set protocol NAME | set rssi auto|DBM"
    }
}

fn job_of(op: Option<Op>) -> Option<Job> {
    match op {
        Some(Op::Scan(scan)) if !scan.background => Some(Job::Scanning),
        Some(Op::Send(_)) => Some(Job::Sending),
        Some(Op::Record(_)) => Some(Job::Recording),
        Some(Op::Spectrum(_)) => Some(Job::Spectrum),
        Some(Op::Find(_)) => Some(Job::Finding),
        Some(Op::Listen(_)) => Some(Job::Listening),
        _ => None,
    }
}

fn text_scope(words: &[&str]) -> Result<Scope, String> {
    Ok(Scope {
        renew_job:0,
        secs: words.first().map(|s| number(s, TEXT_SCAN_MAX_SECS, "seconds")).transpose()?.unwrap_or(0),
        khz: words.get(1).map(|s| number(s, 1_000_000, "kHz")).transpose()?.unwrap_or(0),
    })
}
