#![doc = include_str!("../README.md")]

mod error;
mod runner;
mod state;
mod viewer;

#[cfg(test)]
mod tests;

pub use error::DemoError;
pub use runner::{METHOD_DECREMENT, METHOD_INCREMENT, METHOD_RESET, METHOD_SET_NOTE, RunnerLogic};
pub use state::{
    DEMO_MAX_NOTE_BYTES, DEMO_TYPE_NAME, DemoState, decode_demo_state, demo_registry,
    encode_demo_state,
};
pub use viewer::{
    DemoAction, KEY_CONTROLS, KEY_COUNT, KEY_DECREMENT, KEY_INCREMENT, KEY_NOTE, KEY_NOTE_INPUT,
    KEY_RESET, KEY_ROOT, ViewerLogic,
};
