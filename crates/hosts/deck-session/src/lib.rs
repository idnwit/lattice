#![doc = include_str!("../README.md")]

mod directory;
mod error;
mod link;
mod queue;
mod session;
mod slot;
mod task;

pub use error::{InputOutcome, SessionInputError};
pub use queue::{DECK_INTENT_QUEUE_LEN, INTENT_APP_ERROR, INTENT_QUEUE_FULL, INTENT_RESET};
pub use session::{DeckSession, DeckViewer};
pub use task::DeckTask;
