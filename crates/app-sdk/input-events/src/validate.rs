use lattice_view_tree::MAX_NODE_KEY_BYTES;

use crate::codec::encode_event;
use crate::error::InputEventError;
use crate::types::{InputEvent, InputEventRecord, KeyName};

/// Largest serialized input event in bytes.
pub const IE_MAX_EVENT_BYTES: usize = 8192;

/// Validates one input event exactly as a wire decode boundary does.
///
/// Construction is unchecked; hosts and viewers call this before accepting
/// an already decoded value.
///
/// # Errors
///
/// Returns the first structural or bound violation.
pub fn validate_event(record: &InputEventRecord) -> Result<(), InputEventError> {
    if record.key.is_empty() {
        return Err(InputEventError::EmptyKey);
    }
    if record.key.len() > MAX_NODE_KEY_BYTES {
        return Err(InputEventError::Bound { what: "key-bytes" });
    }
    validate_payload(&record.event)?;
    if encode_event(record).len() > IE_MAX_EVENT_BYTES {
        return Err(InputEventError::Bound {
            what: "event-bytes",
        });
    }
    Ok(())
}

fn validate_payload(event: &InputEvent) -> Result<(), InputEventError> {
    match event {
        InputEvent::Key {
            name: KeyName::Character(text),
            ..
        } if text.chars().count() != 1 => Err(InputEventError::InvalidCharacter),
        InputEvent::Resize { cols, rows } if *cols == 0 || *rows == 0 => {
            Err(InputEventError::ZeroResizeDimension)
        }
        _ => Ok(()),
    }
}
