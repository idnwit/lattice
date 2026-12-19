#![doc = include_str!("../README.md")]

// Generated code names its runtime through `::lattice_app_guest`, so the same
// path resolves inside this crate and in app crates expanding the macros.
extern crate self as lattice_app_guest;

// The one unsafe item of this crate: the generated WIT bindings. Their
// SAFETY argument is the module documentation of `abi.rs`.
#[allow(unsafe_code)]
mod abi;
#[cfg(feature = "async")]
mod async_runner;
#[cfg(feature = "v1_4")]
mod async_runner_v1_4;
mod cell;
mod export;
/// 1.3.0 async filesystem capability over `futures::io` traits.
#[cfg(feature = "async")]
pub mod fs;
/// Guest-side transfer chunk bound matching `MAX_TRANSFER_CHUNK_BYTES`.
#[cfg(feature = "async")]
pub(crate) const MAX_TRANSFER_CHUNK_BYTES: usize = 65_536;
/// 1.2.0 runner read-only filesystem capability types and host calls.
#[cfg(feature = "v1_2")]
pub mod fs_host;
/// 1.3.0 async outbound TCP capability over `futures::io` traits.
#[cfg(feature = "async")]
pub mod net;
/// 1.1.0 process capability types and host calls.
pub mod process;
mod runner;
mod runner_v1_1;
#[cfg(feature = "v1_2")]
mod runner_v1_2;
/// Guest task spawning over `wit-bindgen` async-spawn.
#[cfg(feature = "async")]
pub mod task;
/// 1.4.0 async timer capability over `futures-rs` traits.
#[cfg(feature = "v1_4")]
pub mod time;
mod viewer;
/// 1.1.0 viewer settings, effects, and query host calls.
pub mod viewer_host;
mod viewer_v1_1;
#[cfg(feature = "v1_2")]
mod viewer_v1_2;
#[cfg(feature = "async")]
mod viewer_v1_3;
#[cfg(feature = "v1_4")]
mod viewer_v1_4;

#[cfg(test)]
mod tests;

#[cfg(feature = "async")]
pub use async_runner::AsyncRunner;
#[cfg(feature = "v1_2")]
pub use fs_host::{DirListing, Entry, EntryKind, FsError};
pub use process::{
    ExitStatus, ProcError, ProcEvent, ProcExit, ProcOutput, ProcRef, ProcResize, ProcessError,
    ProcessEvent, Signal, Size,
};
pub use runner::Runner;
#[cfg(feature = "async")]
pub use task::{JoinHandle, MAX_GUEST_SPAWNED_TASKS, SpawnError, spawn};
pub use viewer::{Action, INVALID_INPUT_EVENT, RenderEnv, Viewer};

/// View-tree contract: the [`ViewTree`](view_tree::ViewTree) a viewer renders.
pub use lattice_view_tree as view_tree;

/// Input-event contract: the [`InputEventRecord`](input_events::InputEventRecord) a viewer handles.
pub use lattice_input_events as input_events;

/// State-node contract: the root [`Node`](sync_state::Node) a runner owns.
pub use lattice_sync_state as sync_state;

/// Support for the export macros; not public API.
#[doc(hidden)]
pub mod __private {
    pub use crate::abi::v1_1::{runner_v1_1, viewer_v1_1};
    #[cfg(feature = "v1_2")]
    pub use crate::abi::v1_2::{runner_v1_2, viewer_v1_2};
    #[cfg(feature = "async")]
    pub use crate::abi::v1_3::{runner_v1_3, viewer_v1_3};
    #[cfg(feature = "v1_4")]
    pub use crate::abi::v1_4::{runner_v1_4, viewer_v1_4};
    pub use crate::abi::{runner, viewer};
    #[cfg(feature = "async")]
    pub use crate::async_runner::RunnerExportV1_3;
    #[cfg(feature = "v1_4")]
    pub use crate::async_runner_v1_4::RunnerExportV1_4;
    pub use crate::runner::RunnerExport;
    pub use crate::runner_v1_1::RunnerExportV1_1;
    #[cfg(feature = "v1_2")]
    pub use crate::runner_v1_2::RunnerExportV1_2;
    #[cfg(feature = "async")]
    pub use crate::task;
    pub use crate::viewer::ViewerExport;
    pub use crate::viewer_v1_1::ViewerExportV1_1;
    #[cfg(feature = "v1_2")]
    pub use crate::viewer_v1_2::ViewerExportV1_2;
    #[cfg(feature = "async")]
    pub use crate::viewer_v1_3::ViewerExportV1_3;
    #[cfg(feature = "v1_4")]
    pub use crate::viewer_v1_4::ViewerExportV1_4;
    pub use wit_bindgen;
}
