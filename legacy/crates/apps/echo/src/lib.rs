#![doc = include_str!("../README.md")]

mod api;
mod model;
#[cfg(feature = "runner")]
mod runner;
#[cfg(feature = "viewer")]
mod viewer;

pub use api::{
    EchoApi, EchoApiAction, EchoApiClient, EchoApiRunner, EchoError, EchoParams, MAX_TEXT_BYTES,
    Message,
};
pub use model::{EchoState, Line};
#[cfg(feature = "runner")]
pub use runner::{Echo, LINES_CAP};
#[cfg(feature = "viewer")]
pub use viewer::EchoViewer;

// The package modules: ABI v0 exports on wasm32, nothing natively (D43).
// A wasm32 build enables one of `runner` and `viewer`.
#[cfg(feature = "runner")]
lattice_app_guest::export_runner!(EchoApiRunner<Echo>);
#[cfg(feature = "viewer")]
lattice_app_guest::export_viewer!(EchoViewer);

/// App id, as in `app.toml`.
pub const APP_ID: &str = "dev.lattice.echo";
