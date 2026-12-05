//! The `power` engine's API: the battery, its low and empty alarms, power off and reboot.

use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "power";

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    #[prost(message, tag = "1")]
    Get(Get),
    #[prost(message, tag = "2")]
    PowerOff(PowerOff),
    #[prost(message, tag = "3")]
    Reboot(Reboot),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

#[derive(Clone, PartialEq, Message)]
pub struct PowerOff {}

#[derive(Clone, PartialEq, Message)]
pub struct Reboot {}

#[derive(Clone, PartialEq, Message)]
pub struct Battery {
    #[prost(uint32, tag = "1")]
    pub pct: u32,
    /// As the gauge says it: Charging, Discharging, Full, Not charging.
    #[prost(string, tag = "2")]
    pub status: String,
    #[prost(uint32, optional, tag = "3")]
    pub voltage_mv: Option<u32>,
    #[prost(int32, optional, tag = "4")]
    pub current_ma: Option<i32>,
    #[prost(int32, optional, tag = "5")]
    pub temp_c10: Option<i32>,
    #[prost(uint32, optional, tag = "6")]
    pub cycles: Option<u32>,
    /// Some power supply is online: a charger or USB is plugged in.
    #[prost(bool, tag = "7")]
    pub supply_online: bool,
}

impl Battery {
    pub fn charging(&self) -> bool {
        matches!(self.status.as_str(), "Charging" | "Full")
    }

    /// Plugged in, whether or not the battery is taking charge right now.
    pub fn external_power(&self) -> bool {
        self.supply_online || matches!(self.status.as_str(), "Charging" | "Full" | "Not charging")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Shutdown {
    None = 0,
    PowerOff = 1,
    Reboot = 2,
}

/// Every reply, and the event sent whenever any of it changes.
#[derive(Clone, PartialEq, Message)]
pub struct State {
    #[prost(message, optional, tag = "1")]
    pub battery: Option<Battery>,
    /// Low and on battery; clears once charging or a few percent fuller.
    #[prost(bool, tag = "2")]
    pub low: bool,
    /// Empty, confirmed by a second reading and the cell voltage: time to power off.
    #[prost(bool, tag = "3")]
    pub empty: bool,
    #[prost(enumeration = "Shutdown", tag = "4")]
    pub shutdown: i32,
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
    /// A power off or reboot was asked for and did not happen.
    #[prost(string, tag = "2")]
    ShutdownFailed(String),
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
    let mut words = match &s.battery {
        Some(b) => {
            let mut w = vec![format!("{}%", b.pct), b.status.clone()];
            w.extend(b.voltage_mv.map(|mv| format!("{}.{:02} V", mv / 1000, mv % 1000 / 10)));
            w.extend(b.current_ma.map(|ma| format!("{ma} mA")));
            w.extend(b.temp_c10.map(|t| format!("{}{}.{} C", if t < 0 { "-" } else { "" }, t.abs() / 10, t.abs() % 10)));
            w.extend(b.cycles.map(|c| format!("{c} cycles")));
            if b.supply_online {
                w.push("plugged in".into());
            }
            w
        }
        None => vec!["no battery".into()],
    };
    words.extend(s.low.then(|| "LOW".to_string()));
    words.extend(s.empty.then(|| "EMPTY".to_string()));
    match Shutdown::try_from(s.shutdown) {
        Ok(Shutdown::PowerOff) => words.push("powering off".into()),
        Ok(Shutdown::Reboot) => words.push("rebooting".into()),
        _ => {}
    }
    words.join(", ")
}

pub struct Text;

impl super::TextApi for Text {
    fn engine(&self) -> &'static str {
        NAME
    }

    fn parse(&self, words: &str) -> Result<Vec<u8>, String> {
        let op = match words.trim() {
            "get" => Op::Get(Get {}),
            "off" => Op::PowerOff(PowerOff {}),
            "reboot" => Op::Reboot(Reboot {}),
            _ => return Err(format!("power: {}", self.usage())),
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
            Ok(Some(Happened::ShutdownFailed(why))) => format!("shutdown failed: {why}"),
            Ok(None) => "empty event".into(),
            Err(e) => format!("undecodable event: {e}"),
        }
    }

    fn usage(&self) -> &'static str {
        "get | off | reboot"
    }
}
