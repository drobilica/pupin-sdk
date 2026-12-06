//! pupin-engine: engines are small on-device services that own one area (power, Wi-Fi, the
//! radio, ...). Every UI, on the device or remote, talks to them the same way. This crate is
//! the runtime engines run in ([`Host`]), the client UIs use ([`Client`]), and the typed APIs
//! of each engine ([`api`]). MIT licensed.

pub mod access;
pub mod api;
mod client;
mod engine;
mod host;
mod link;
pub mod systemd;
mod wake;
#[cfg(any(test, feature = "test-engine"))]
pub mod test_engine;

pub use client::{CallError, Client, SOCKET_DIR, engines_in, socket_in, socket_path};
pub use engine::{Engine, Outcome, Refusal};
pub use host::Host;
pub use link::{EngineLink, LinkNews};
pub use wake::{Ringer, Wake};
pub use megalink_proto::{EngineEvent, FailureCode};

#[cfg(test)]
mod tests;
