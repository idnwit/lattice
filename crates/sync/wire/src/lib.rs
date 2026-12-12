#![doc = include_str!("../README.md")]

mod codec;
mod error;
mod message;
mod name;

#[cfg(test)]
mod tests;

pub use codec::{decode_message, encode_message};
pub use error::SyncWireError;
pub use message::SyncMessage;
pub use name::{MAX_STREAM_NAME_BYTES, validate_stream_name};
