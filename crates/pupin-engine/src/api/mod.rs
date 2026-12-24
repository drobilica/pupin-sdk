//! Each engine's API: its messages, which calls need control, and a short text form so the
//! `megalink` command line can call any engine without knowing it in advance.

pub mod bluetooth;
pub mod display;
pub mod files;
pub mod ir;
pub mod nfc;
pub mod power;
pub mod sound;
pub mod subghz;
pub mod test;
pub mod wifi;

/// Sub-GHz serializes commands and arbitrates the radio by job ID.
/// Permission checks still apply to every request on both transports.
pub fn shared_control(engine: &str) -> bool {
    engine == subghz::NAME
}

/// The text form of an engine's API, for command lines and logs.
pub trait TextApi {
    fn engine(&self) -> &'static str;

    /// `words` as an encoded call.
    fn parse(&self, words: &str) -> Result<Vec<u8>, String>;

    /// Whether the call changes something, so it must be sent with the control flag.
    fn needs_control(&self, call: &[u8]) -> bool;

    fn reply(&self, data: &[u8]) -> String;

    fn event(&self, data: &[u8]) -> String;

    /// Whether the call goes on after its reply, e.g. a Wi-Fi connect; the command line then
    /// waits for the event [`finished`](Self::finished) recognises.
    fn pending(&self, _call: &[u8], _reply: &[u8]) -> bool {
        false
    }

    /// The outcome, when `event` ends a pending call.
    fn finished(&self, _call: &[u8], _event: &[u8]) -> Option<Result<String, String>> {
        None
    }

    /// The call with `input` (the command line's stdin) added, for a call that takes it.
    fn input(&self, _call: &[u8], _input: String) -> Option<Vec<u8>> {
        None
    }

    /// One line per call, for `megalink --help`.
    fn usage(&self) -> &'static str;
}

pub fn all() -> &'static [&'static dyn TextApi] {
    &[&bluetooth::Text, &display::Text, &ir::Text, &nfc::Text, &power::Text, &sound::Text, &subghz::Text, &test::Text, &wifi::Text]
}

pub fn text(engine: &str) -> Option<&'static dyn TextApi> {
    all().iter().copied().find(|a| a.engine() == engine)
}

/// Words split at spaces; double quotes keep a name with spaces together.
pub(crate) fn words(text: &str) -> Result<Vec<String>, String> {
    let (mut out, mut word, mut quoted, mut started) = (Vec::new(), String::new(), false, false);
    for c in text.chars() {
        match c {
            '"' => (quoted, started) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c => (word, started) = (word + &c.to_string(), true),
        }
    }
    if quoted {
        return Err("unclosed quote".into());
    }
    if started {
        out.push(word);
    }
    Ok(out)
}
