//! Session input refusals and outcomes.

use lattice_deck_bridge::InputError;
use lattice_deck_model::DeckInputError;
use thiserror::Error;

/// Input refused before any intent was queued.
///
/// Every viewer-input refusal is also recorded as the instance's
/// not-delivered notice, so no refusal is silent.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SessionInputError {
    /// The deck model refused the input.
    #[error("input routing: {0}")]
    Route(#[source] DeckInputError),
    /// The instance's viewer could not handle the event.
    #[error("viewer input: {0}")]
    Viewer(#[source] InputError),
}

impl SessionInputError {
    /// Stable machine-readable code, as shown in the refusal notice.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Route(error) => error.code(),
            Self::Viewer(error) => error.code(),
        }
    }
}

/// Result of one accepted shell input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputOutcome {
    /// Device-local chrome consumed the input.
    Chrome,
    /// The viewer handled the input.
    Viewer {
        /// Intents sent on the instance's channel in viewer action order.
        queued: usize,
        /// Intents refused at a pending bound (WH-48); each has a notice.
        refused: usize,
    },
}
