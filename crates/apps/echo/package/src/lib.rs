#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_sync_state::Registry;

/// Application identifier of the test-only echo latency app.
pub const APP_ID: &str = "dev.lattice.echo";
/// Echo app state schema version.
pub const SCHEMA_VERSION: u32 = 1;
/// Committed runner component bytes.
pub const RUNNER_COMPONENT: &[u8] = include_bytes!("../components/runner.component.wasm");
/// Committed viewer component bytes.
pub const VIEWER_COMPONENT: &[u8] = include_bytes!("../components/viewer.component.wasm");
/// Committed canonical package bytes.
pub const PACKAGE_BYTES: &[u8] = include_bytes!("../components/echo.package");
/// Committed package identifier text.
pub const CANONICAL_PACKAGE_ID: &str = include_str!("../components/echo.package.id");

/// Registry of the echo state schema: a plain map with no objects.
pub fn echo_registry() -> Registry {
    Registry::new()
}
