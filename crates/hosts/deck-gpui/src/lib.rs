#![doc = include_str!("../README.md")]

mod describe;
#[cfg(test)]
mod fixtures;
pub mod fonts;
mod render;
pub mod tokens;
mod view;

#[cfg(test)]
mod tests;

pub use view::chord_config::{ChordFallbackConfig, ChordFallbackError, FallbackModifiers};
pub use view::{DeckView, Delivery, InputSink, SinkReply};
