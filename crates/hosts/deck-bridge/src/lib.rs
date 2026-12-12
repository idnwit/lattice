#![doc = include_str!("../README.md")]

mod bridge;
mod error;
mod outcome;
mod viewer;

pub use bridge::DeckBridge;
pub use error::{DeckBridgeError, InputError};
pub use outcome::{AppIntent, RenderOutcome, StateRefresh, ViewerUnavailable};
pub use viewer::{ViewerDriver, ViewerFactory};

#[cfg(test)]
mod tests;
