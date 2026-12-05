//! The radio engines' saved files: what they answer (names, a file's text, or the name a save
//! chose), and the calls that rename them or bring one in.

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

/// Renames a saved file; refused when `to` is taken.
#[derive(Clone, PartialEq, Message)]
pub struct Rename {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub to: String,
}

/// Saves a file brought in from elsewhere, refused unless the engine can read it: under `name`,
/// or the next free name after it unless `replace`. Answers [`Answer::Saved`].
#[derive(Clone, PartialEq, Message)]
pub struct Put {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub text: String,
    #[prost(bool, tag = "3")]
    pub replace: bool,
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
