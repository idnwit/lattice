#![doc = include_str!("../README.md")]

mod bindings;
mod convert;
mod engine;
mod error;
mod host;
mod host_impls;
mod inspect;
mod inspect_types;
mod inspect_v1_1;
mod limits;
mod runner;
mod runner_v1_1;
mod store;
#[cfg(feature = "test-support")]
pub mod test_support;
mod viewer;
mod viewer_v1_1;

pub use engine::WasmEngine;
pub use error::WasmEngineError;
pub use host::{
    ProcessHost, ProcessTransactionMode, RunnerGrants, UnavailableProcessHost, ViewerGrants,
    ViewerHost,
};
pub use limits::EngineLimits;
pub use runner::{CompiledRunner, RunnerInstance};
pub use runner_v1_1::{CompiledRunnerV1_1, RunnerInstanceV1_1};
pub use viewer::{CompiledViewer, ViewerInstance};
pub use viewer_v1_1::{CompiledViewerV1_1, ViewerInstanceV1_1};
