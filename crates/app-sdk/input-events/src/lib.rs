#![doc = include_str!("../README.md")]

mod codec;
mod error;
mod types;
mod validate;

#[cfg(test)]
mod tests;

pub use codec::{decode_event, encode_event};
pub use error::InputEventError;
pub use types::{InputEvent, InputEventRecord, KeyName};
pub use validate::{IE_MAX_EVENT_BYTES, validate_event};
