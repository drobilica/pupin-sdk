//! Each engine's API: its messages, which calls need control, and a short text form so the
//! `megalink` command line can call any engine without knowing it in advance.

pub mod display;
pub mod power;
pub mod test;

/// The text form of an engine's API, for command lines and logs.
pub trait TextApi {
    fn engine(&self) -> &'static str;

    /// `words` as an encoded call.
    fn parse(&self, words: &str) -> Result<Vec<u8>, String>;

    /// Whether the call changes something, so it must be sent with the control flag.
    fn needs_control(&self, call: &[u8]) -> bool;

    fn reply(&self, data: &[u8]) -> String;

    fn event(&self, data: &[u8]) -> String;

    /// One line per call, for `megalink --help`.
    fn usage(&self) -> &'static str;
}

pub fn all() -> &'static [&'static dyn TextApi] {
    &[&display::Text, &power::Text, &test::Text]
}

pub fn text(engine: &str) -> Option<&'static dyn TextApi> {
    all().iter().copied().find(|a| a.engine() == engine)
}
