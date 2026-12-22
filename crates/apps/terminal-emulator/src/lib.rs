#![doc = include_str!("../README.md")]

mod bounds;
mod cell;
mod clipboard;
mod control;
mod csi;
mod csi_private;
mod emulator;
mod error;
mod grid;
mod grid_edit;
mod grid_print;
mod input;
mod input_key;
mod input_mouse;
mod input_paste;
mod keyboard;
mod line;
mod modes;
mod perform;
mod publication;
mod query;
mod scrollback;
mod state;
mod style;
mod title;

pub use bounds::{
    MAX_CLIPBOARD_TEXT_BYTES, MAX_KEYBOARD_STACK, MAX_REPLY_BYTES, MAX_SCROLLBACK_PAGE,
    MAX_SCROLLBACK_ROWS, MAX_TITLE_BYTES,
};
pub use emulator::Emulator;
pub use error::EmulatorError;
pub use input::{KeyAction, KeyRequest, Modifiers, MouseRequest};
pub use modes::{MouseEncoding, MouseMode};
pub use publication::Publication;
pub use scrollback::{ScrollbackMeta, ScrollbackPage, ScrollbackRow};
