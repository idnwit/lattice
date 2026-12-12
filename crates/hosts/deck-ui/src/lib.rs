#![doc = include_str!("../README.md")]

mod chrome;
mod notice;
mod shell;
mod style;
pub mod tokens;
mod tree;

pub use shell::{InputSink, deck_shell};
pub use tree::{Delivery, EventSink, ViewerEvent, view_tree};
