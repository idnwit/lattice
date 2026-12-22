use lattice_view_tree::MAX_NODE_KEY_BYTES;

use crate::codec::encode_event;
use crate::error::InputEventError;
use crate::types::{InputEvent, InputEventRecord, KeyName, MouseAction, MouseButton};

/// Largest serialized input event in bytes.
pub const IE_MAX_EVENT_BYTES: usize = 65_536;
/// Largest `paste` text in UTF-8 bytes.
pub const IE_MAX_PASTE_BYTES: usize = 65_408;
/// Most pending input events per viewer.
pub const IE_MAX_PENDING_EVENTS: usize = 256;
/// Most delivered input events per viewer in a rolling second.
pub const IE_MAX_EVENTS_PER_SECOND: usize = 1_000;

/// Validates one input event exactly as a wire decode boundary does.
///
/// Construction is unchecked; hosts and viewers call this before accepting
/// an already decoded value.
///
/// # Errors
///
/// Returns the first structural, pair, or bound violation.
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
        InputEvent::Paste { text } if text.len() > IE_MAX_PASTE_BYTES => {
            Err(InputEventError::Bound {
                what: "paste-bytes",
            })
        }
        InputEvent::Mouse { action, button, .. } if !valid_mouse_pair(*action, *button) => {
            Err(InputEventError::InvalidMousePair)
        }
        InputEvent::MultiPress { count, .. } if !(2..=3).contains(count) => {
            Err(InputEventError::InvalidClickCount)
        }
        _ => Ok(()),
    }
}

fn valid_mouse_pair(action: MouseAction, button: MouseButton) -> bool {
    match action {
        MouseAction::Press | MouseAction::Release => matches!(
            button,
            MouseButton::Left | MouseButton::Middle | MouseButton::Right
        ),
        MouseAction::Motion => matches!(
            button,
            MouseButton::None | MouseButton::Left | MouseButton::Middle | MouseButton::Right
        ),
        MouseAction::Wheel => matches!(
            button,
            MouseButton::WheelUp
                | MouseButton::WheelDown
                | MouseButton::WheelLeft
                | MouseButton::WheelRight
        ),
    }
}
