#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

/// Application identifier of the built-in terminal app.
pub const APP_ID: &str = "dev.lattice.terminal";
/// Name of the setting the deck applies to scrolling (TSET-6).
pub const SCROLL_SPEED_SETTING: &str = "scroll_speed";
/// Terminal state schema version.
pub const SCHEMA_VERSION: u32 = 1;
/// Committed runner component bytes.
pub const RUNNER_COMPONENT: &[u8] = include_bytes!("../components/runner.component.wasm");
/// Committed viewer component bytes.
pub const VIEWER_COMPONENT: &[u8] = include_bytes!("../components/viewer.component.wasm");
/// Committed canonical package bytes.
pub const PACKAGE_BYTES: &[u8] = include_bytes!("../components/terminal.package");
/// Committed package identifier text.
pub const CANONICAL_PACKAGE_ID: &str = include_str!("../components/terminal.package.id");

pub use lattice_terminal_common::{
    GRID_SCREEN_TYPE_NAME, GRID_SCREEN_VERSION, TERMINAL_TYPE_NAME, terminal_registry,
};
