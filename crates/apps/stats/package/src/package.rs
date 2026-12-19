//! Built-in worker stats package identity and committed component bytes.

/// Canonical dotted application id (`docs/specs/apps/06-worker-stats.md`).
pub const APP_ID: &str = "dev.lattice.stats";

/// Schema version of the `metrics_history` stream family.
pub const SCHEMA_VERSION: u32 = lattice_stats_common::SCHEMA_VERSION;

/// Runner-world component of `lattice:app@1.4.0`, built by `regen.sh`.
pub static RUNNER_COMPONENT: &[u8] = include_bytes!("../components/runner.component.wasm");

/// Viewer-world component of `lattice:app@1.4.0`, built by `regen.sh`.
pub static VIEWER_COMPONENT: &[u8] = include_bytes!("../components/viewer.component.wasm");

/// Canonical package bytes (PP-32) built by `regen.sh` from `manifest.toml`
/// and the two components above.
pub static PACKAGE_BYTES: &[u8] = include_bytes!("../components/stats.package");

/// Canonical package identifier of [`PACKAGE_BYTES`]: 64 lowercase hex
/// characters of its blake3 hash (PP-2, PP-33).
pub const CANONICAL_PACKAGE_ID: &str = include_str!("../components/stats.package.id").trim_ascii();
