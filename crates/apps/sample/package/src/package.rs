//! Sample package identity, committed component bytes, and the names its
//! guests use.

/// Dotted application id of the sample app.
pub const APP_ID: &str = "dev.lattice.sample";

/// Schema version of the sample instance-state stream family (ID-27).
///
/// The family registers no whole-tree validator (SP-118), so hosts pass an
/// empty registry.
pub const SCHEMA_VERSION: u32 = 1;

/// Runner-world component of `lattice:app@1.0.0`, built by `regen.sh`.
pub static RUNNER_COMPONENT: &[u8] = include_bytes!("../components/runner.component.wasm");

/// Viewer-world component of `lattice:app@1.0.0`, built by `regen.sh`.
pub static VIEWER_COMPONENT: &[u8] = include_bytes!("../components/viewer.component.wasm");

/// Canonical package bytes (PP-32) built by `regen.sh` from `manifest.toml`
/// and the two components above.
pub static PACKAGE_BYTES: &[u8] = include_bytes!("../components/sample.package");

/// Package identifier of [`PACKAGE_BYTES`]: 64 lowercase hex characters of
/// its blake3 hash (PP-2, PP-33).
pub const CANONICAL_PACKAGE_ID: &str = include_str!("../components/sample.package.id").trim_ascii();

/// Action adding 1 to `count`; the viewer emits it for a press on
/// [`KEY_BUMP`].
pub const ACTION_BUMP: &str = "bump";

/// Action committing armed mode `loop`.
pub const ACTION_ARM_LOOP: &str = "arm_loop";

/// Action committing armed mode `grow`.
pub const ACTION_ARM_GROW: &str = "arm_grow";

/// Action committing armed mode `panic`.
pub const ACTION_ARM_PANIC: &str = "arm_panic";

/// Action committing armed mode `viewer`, which makes viewer `render` trap.
pub const ACTION_ARM_VIEWER: &str = "arm_viewer";

/// Action running the armed crash mode.
pub const ACTION_CRASH: &str = "crash";

/// Key of the `Count: <count>` text node.
pub const KEY_COUNT: &str = "sample.count";

/// Key of the bump button.
pub const KEY_BUMP: &str = "sample.bump";
