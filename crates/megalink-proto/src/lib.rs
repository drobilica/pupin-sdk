//! megalink-proto: the wire protocol between a pupinOS device and its clients (CLI, PC viewer,
//! phone apps, simulator). Sans-IO: length-prefixed protobuf messages and the frame codec.
//! MIT licensed.

pub mod frame;
pub mod wire;

pub use frame::{Decoder, Encoder, FRAME_BYTES, HEIGHT, ROW_BYTES, WIDTH};
pub use wire::*;

#[cfg(test)]
mod tests;
