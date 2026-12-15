#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod error;
mod rpc;
mod runner;
mod state;
mod viewer;

#[cfg(test)]
mod tests;

pub use error::TermError;
pub use rpc::{
    KeyAction, ScrollbackBeforeRequest, TermKeyRequest, TermMouseRequest, TermPasteRequest,
    TermResizeRequest, encode_scrollback_error, encode_scrollback_ok,
};
pub use runner::{DEFAULT_COLS, DEFAULT_ROWS, RunnerEffect, RunnerLogic, SHELL_TEMPLATE};
pub use state::{
    GRID_SCREEN_TYPE_NAME, GRID_SCREEN_VERSION, MAX_META_INTEGER, MAX_TITLE_BYTES, MOUSE_MODES,
    SCROLLBACK_META_TYPE_NAME, TERMINAL_TYPE_NAME, TerminalState, decode_terminal_state,
    encode_terminal_state, terminal_registry,
};
pub use viewer::{DEFAULT_FONT_SIZE, KEY_TERMINAL, ViewerAction, ViewerLogic};
