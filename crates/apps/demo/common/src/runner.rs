use crate::error::DemoError;
use crate::state::{
    DEMO_MAX_NOTE_BYTES, DemoState, decode_demo_state, encode_demo_state, validate_demo_state,
};

/// Final action segment incrementing the counter.
pub const METHOD_INCREMENT: &str = "increment";
/// Final action segment decrementing the counter.
pub const METHOD_DECREMENT: &str = "decrement";
/// Final action segment resetting the counter.
pub const METHOD_RESET: &str = "reset";
/// Final action segment replacing the note.
pub const METHOD_SET_NOTE: &str = "set_note";

/// Pure runner-side state owner for the demo app.
pub struct RunnerLogic {
    state: DemoState,
}

impl RunnerLogic {
    /// Creates logic at the DEMO-1 initial state.
    pub const fn new() -> Self {
        Self {
            state: DemoState::initial(),
        }
    }

    /// Handles schema/ABI v1 initialization, whose params are exactly empty.
    ///
    /// # Errors
    ///
    /// [`DemoError::NonEmptyInitParams`] for any nonzero parameter bytes.
    pub fn init(&mut self, params: &[u8]) -> Result<(), DemoError> {
        if params.is_empty() {
            self.state = DemoState::initial();
            Ok(())
        } else {
            Err(DemoError::NonEmptyInitParams)
        }
    }

    /// Loads canonical validated committed state bytes.
    ///
    /// # Errors
    ///
    /// [`DemoError::InvalidState`] when the committed state is malformed or
    /// out of schema. The previous in-memory state remains unchanged.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), DemoError> {
        let state = decode_demo_state(bytes)?;
        self.state = state;
        Ok(())
    }

    /// Applies one exact demo intent after validating its complete payload.
    ///
    /// Invalid methods and payloads never mutate the state.
    ///
    /// # Errors
    ///
    /// [`DemoError::UnknownMethod`], [`DemoError::InvalidPayload`],
    /// [`DemoError::NoteTooLarge`], or [`DemoError::InvalidState`].
    pub fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), DemoError> {
        let mut next = self.state.clone();
        match method {
            METHOD_INCREMENT => {
                require_empty_payload(payload)?;
                next.increment();
            }
            METHOD_DECREMENT => {
                require_empty_payload(payload)?;
                next.decrement();
            }
            METHOD_RESET => {
                require_empty_payload(payload)?;
                next.reset();
            }
            METHOD_SET_NOTE => {
                let note = decode_note_payload(payload)?;
                if note.len() > DEMO_MAX_NOTE_BYTES {
                    return Err(DemoError::NoteTooLarge);
                }
                next.set_note(note);
            }
            _ => return Err(DemoError::UnknownMethod),
        }
        validate_demo_state(&next)?;
        self.state = next;
        Ok(())
    }

    /// Canonical committed-state bytes for the current state.
    pub fn state_bytes(&self) -> Vec<u8> {
        encode_demo_state(&self.state)
    }

    /// The current validated state.
    pub const fn state(&self) -> &DemoState {
        &self.state
    }
}

impl Default for RunnerLogic {
    fn default() -> Self {
        Self::new()
    }
}

fn require_empty_payload(payload: &[u8]) -> Result<(), DemoError> {
    if payload.is_empty() {
        Ok(())
    } else {
        Err(DemoError::InvalidPayload)
    }
}

pub(crate) fn decode_note_payload(payload: &[u8]) -> Result<String, DemoError> {
    let note: String = postcard::from_bytes(payload).map_err(|_| DemoError::InvalidPayload)?;
    if encode_note_payload(&note) != payload {
        return Err(DemoError::InvalidPayload);
    }
    Ok(note)
}

#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for str: no IO or custom serializer errors"
)]
pub(crate) fn encode_note_payload(note: &str) -> Vec<u8> {
    postcard::to_allocvec(note).expect("serializing a string to a Vec is infallible")
}
