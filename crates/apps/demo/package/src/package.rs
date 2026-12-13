//! Built-in demo package identity and committed component bytes.

/// Canonical dotted application id of the demo app (`docs/specs/apps/00-demo.md`).
pub const APP_ID: &str = "dev.lattice.demo";

/// Provisional opaque package id projected into the instance directory.
///
/// TBD: PP-2 derives the id from canonical package bytes, which are not yet
/// specified; until then the id is the app id plus this crate's version.
pub const PACKAGE_ID: &str = concat!("dev.lattice.demo@", env!("CARGO_PKG_VERSION"));

/// Schema version of the demo instance-state stream family (DEMO-13).
pub const SCHEMA_VERSION: u32 = 1;

/// Runner-world component of `lattice:app@1.0.0`, built by `regen.sh`.
pub static RUNNER_COMPONENT: &[u8] = include_bytes!("../components/runner.component.wasm");

/// Viewer-world component of `lattice:app@1.0.0`, built by `regen.sh`.
pub static VIEWER_COMPONENT: &[u8] = include_bytes!("../components/viewer.component.wasm");
