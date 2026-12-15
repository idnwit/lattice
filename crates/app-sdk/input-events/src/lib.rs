#![doc = include_str!("../README.md")]

mod codec;
mod error;
mod types;
mod validate;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_v1;

pub use codec::{decode_event, encode_event};
pub use error::InputEventError;
pub use types::{InputEvent, InputEventRecord, KeyName, MouseAction, MouseButton};
pub use validate::{
    IE_MAX_EVENT_BYTES, IE_MAX_EVENTS_PER_SECOND, IE_MAX_PASTE_BYTES, IE_MAX_PENDING_EVENTS,
    validate_event,
};
