//! What the radio engines answer about their saved files: names, a file's text, or the name a
//! save chose.

use prost::{Message, Oneof};

#[derive(Clone, PartialEq, Oneof)]
pub enum Answer {
    #[prost(message, tag = "2")]
    Names(Names),
    /// A file, in Flipper's text format.
    #[prost(string, tag = "3")]
    Text(String),
    /// The name a save wrote the file under.
    #[prost(string, tag = "4")]
    Saved(String),
}

#[derive(Clone, PartialEq, Message)]
pub struct Names {
    #[prost(string, repeated, tag = "1")]
    pub names: Vec<String>,
}

/// The text form; `none` when there are no names, e.g. "no remotes".
pub fn text(answer: Answer, none: &str) -> String {
    match answer {
        Answer::Text(text) => text,
        Answer::Names(n) if n.names.is_empty() => none.into(),
        Answer::Names(n) => n.names.join("\n"),
        Answer::Saved(name) => format!("saved as {name}"),
    }
}
