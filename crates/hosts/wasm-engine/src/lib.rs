#![doc = include_str!("../README.md")]

mod bindings;
mod engine;
mod error;
mod inspect;
mod limits;
mod runner;
mod viewer;

pub use engine::WasmEngine;
pub use error::WasmEngineError;
pub use limits::EngineLimits;
pub use runner::{CompiledRunner, RunnerInstance};
pub use viewer::{CompiledViewer, ViewerInstance};
