//! The `display` engine's API: brightness, the screen-off time, the system theme, and the
//! light (on, dimmed, off) the shell asks for as the device goes idle.

use prost::{Enumeration, Message, Oneof};

pub const NAME: &str = "display";

#[derive(Clone, PartialEq, Message)]
pub struct Call {
    #[prost(oneof = "Op", tags = "1, 2, 3, 4, 5")]
    pub op: Option<Op>,
}

#[derive(Clone, PartialEq, Oneof)]
pub enum Op {
    #[prost(message, tag = "1")]
    Get(Get),
    #[prost(message, tag = "2")]
    SetBrightness(SetBrightness),
    #[prost(message, tag = "3")]
    SetScreenOff(SetScreenOff),
    #[prost(message, tag = "4")]
    SetTheme(SetTheme),
    #[prost(message, tag = "5")]
    SetLight(SetLight),
}

#[derive(Clone, PartialEq, Message)]
pub struct Get {}

/// Percent, 10 to 100.
#[derive(Clone, PartialEq, Message)]
pub struct SetBrightness {
    #[prost(uint32, tag = "1")]
    pub pct: u32,
}

/// Seconds without a key before the screen dims; 0 is never.
#[derive(Clone, PartialEq, Message)]
pub struct SetScreenOff {
    #[prost(uint32, tag = "1")]
    pub seconds: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct SetTheme {
    #[prost(string, tag = "1")]
    pub name: String,
}

/// Not kept: the shell sets it as the device goes idle and wakes.
#[derive(Clone, PartialEq, Message)]
pub struct SetLight {
    #[prost(enumeration = "Light", tag = "1")]
    pub light: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Enumeration)]
pub enum Light {
    On = 0,
    Dim = 1,
    Off = 2,
}

/// Every reply, and the event sent whenever any of it changes.
#[derive(Clone, PartialEq, Message)]
pub struct State {
    #[prost(uint32, tag = "1")]
    pub brightness: u32,
    #[prost(uint32, tag = "2")]
    pub screen_off_s: u32,
    #[prost(string, tag = "3")]
    pub theme: String,
    #[prost(enumeration = "Light", tag = "4")]
    pub light: i32,
    /// The themes to choose from, for settings screens.
    #[prost(string, repeated, tag = "5")]
    pub themes: Vec<String>,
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

fn light_name(light: Light) -> &'static str {
    match light {
        Light::On => "on",
        Light::Dim => "dim",
        Light::Off => "off",
    }
}

fn describe(s: &State) -> String {
    let off = if s.screen_off_s == 0 { "never".to_string() } else { format!("{} s", s.screen_off_s) };
    format!("brightness {}%, screen off after {off}, theme {}, light {} (themes: {})", s.brightness, s.theme, light_name(s.light()), s.themes.join(", "))
}

pub struct Text;

impl super::TextApi for Text {
    fn engine(&self) -> &'static str {
        NAME
    }

    fn parse(&self, words: &str) -> Result<Vec<u8>, String> {
        let number = |v: &str| v.parse().map_err(|_| format!("not a number: {v}"));
        let op = match words.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["get"] => Op::Get(Get {}),
            ["brightness", v] => Op::SetBrightness(SetBrightness { pct: number(v)? }),
            ["screen-off", v] => Op::SetScreenOff(SetScreenOff { seconds: number(v)? }),
            ["theme", name] => Op::SetTheme(SetTheme { name: name.to_string() }),
            ["light", "on"] => Op::SetLight(SetLight { light: Light::On as i32 }),
            ["light", "dim"] => Op::SetLight(SetLight { light: Light::Dim as i32 }),
            ["light", "off"] => Op::SetLight(SetLight { light: Light::Off as i32 }),
            _ => return Err(format!("display: {}", self.usage())),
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
        self.reply(data)
    }

    fn usage(&self) -> &'static str {
        "get | brightness PCT | screen-off SECONDS | theme NAME | light on|dim|off"
    }
}
