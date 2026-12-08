#![doc = include_str!("../README.md")]

mod api;
mod model;
#[cfg(feature = "runner")]
mod runner;
#[cfg(feature = "viewer")]
mod viewer;

pub use api::{
    Input, Resize, TermError, TermParams, TerminalApi, TerminalApiAction, TerminalApiClient,
    TerminalApiRunner,
};
pub use model::{Attrs, Color, Cursor, Row, Run, Size, TermState};
#[cfg(feature = "runner")]
pub use runner::{SCROLLBACK_CAP, Terminal};
#[cfg(feature = "viewer")]
pub use viewer::{TermViewer, key_bytes};

// The package modules: ABI v0 exports on wasm32, nothing natively (D43).
// A wasm32 build enables one of `runner` and `viewer`.
#[cfg(feature = "runner")]
lattice_app_guest::export_runner!(TerminalApiRunner<Terminal>);
#[cfg(feature = "viewer")]
lattice_app_guest::export_viewer!(TermViewer);

/// App id, as in `app.toml`.
pub const APP_ID: &str = "dev.lattice.terminal";
