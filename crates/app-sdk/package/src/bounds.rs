//! Package byte and cache bounds of the constants tables of
//! `docs/specs/app_sdk/12-package-rpc.md` and
//! `docs/specs/app_sdk/12-package-provisioning.md`, plus the capability
//! bounds the manifest and build contracts expose. Each value is the crate's
//! chosen `code const`. The crate tests assert the cross-bound rules PP-39,
//! PP-40, PKR-13, PKR-14, and PKR-20 at compile time.

use std::time::Duration;

/// Largest canonical package byte sequence (`MAX_PACKAGE_BYTES`, PKR-15).
///
/// 1023 KiB leaves room for the `pkg.get` `ok` variant tag and the
/// three-byte list length varint inside one 1 MiB RPC frame (PKR-13); the
/// crate tests assert that against `MAX_FRAME_LEN`.
pub const MAX_PACKAGE_BYTES: usize = 1_047_552;

/// Largest `packages` list of one `pkg.inventory` request
/// (`PKG_MAX_INVENTORY`, PKR-5).
///
/// One deck embeds a handful of built-in packages; 256 entries of 65
/// encoded bytes each stay far below one frame (PKR-14).
pub const PKG_MAX_INVENTORY: usize = 256;

/// Largest number of packages in one worker cache
/// (`PKG_MAX_CACHED_PACKAGES`, PP-41).
///
/// Four full inventories, because v1 never evicts (PP-38) and each deck
/// release adds new package ids.
pub const PKG_MAX_CACHED_PACKAGES: usize = 1024;

/// Largest total canonical package bytes in one worker cache
/// (`PKG_MAX_CACHE_BYTES`, PP-41).
pub const PKG_MAX_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// Longest wait for the response of one worker `pkg.get`
/// (`PKG_FETCH_DEADLINE`, PKR-17): 30 s.
///
/// One `MAX_PACKAGE_BYTES` response takes 16 s at 64 KiB/s (PKR-20); the
/// rest is margin for relay paths.
pub const PKG_FETCH_DEADLINE: Duration = Duration::from_secs(30);

/// Largest effect payload byte sequence (EF-26).
pub const MAX_EFFECT_PAYLOAD_BYTES: usize = lattice_wasm_runtime::MAX_EFFECT_PAYLOAD_BYTES;

/// Largest manifest query action count (MF-30).
pub const MAX_MANIFEST_QUERIES: usize = lattice_wasm_runtime::MAX_MANIFEST_QUERIES;

/// Largest canonical encoded process event (PR-40).
pub const MAX_PROCESS_EVENT_BYTES: usize = lattice_wasm_runtime::MAX_PROCESS_EVENT_BYTES;

/// Largest terminal PTY column count (PR-40).
pub const MAX_PTY_COLS: u16 = lattice_wasm_runtime::MAX_PTY_COLS;

/// Largest terminal PTY row count (PR-40).
pub const MAX_PTY_ROWS: u16 = lattice_wasm_runtime::MAX_PTY_ROWS;

/// Largest app query response payload (WA-23).
pub const MAX_QUERY_RESPONSE_BYTES: usize = lattice_wasm_runtime::MAX_QUERY_RESPONSE_BYTES;

/// Largest canonical `SettingsSnapshot` (ST-37).
pub const MAX_SETTINGS_SNAPSHOT_BYTES: usize = lattice_wasm_runtime::MAX_SETTINGS_SNAPSHOT_BYTES;

/// Largest setting name in bytes (ST-31).
pub const MAX_SETTING_NAME_BYTES: usize = lattice_wasm_runtime::MAX_SETTING_NAME_BYTES;

/// Largest setting title or description in bytes (ST-31).
pub const MAX_SETTING_TEXT_BYTES: usize = lattice_wasm_runtime::MAX_SETTING_TEXT_BYTES;

/// Largest enum values list of one setting (ST-31).
pub const MAX_SETTING_VALUES: usize = lattice_wasm_runtime::MAX_SETTING_VALUES;

/// Largest spawn template argument count (PR-41).
pub const MAX_SPAWN_ARGS: usize = lattice_wasm_runtime::MAX_SPAWN_ARGS;

/// Largest spawn template argument length (PR-41).
pub const MAX_SPAWN_ARG_BYTES: usize = lattice_wasm_runtime::MAX_SPAWN_ARG_BYTES;

/// Largest spawn template environment entry length (PR-41).
pub const MAX_SPAWN_ENV_BYTES: usize = lattice_wasm_runtime::MAX_SPAWN_ENV_BYTES;

/// Largest spawn template environment entry count (PR-41).
pub const MAX_SPAWN_ENV_VARS: usize = lattice_wasm_runtime::MAX_SPAWN_ENV_VARS;

/// Largest spawn template name in bytes (PR-41).
pub const MAX_SPAWN_NAME_BYTES: usize = lattice_wasm_runtime::MAX_SPAWN_NAME_BYTES;

/// Largest setting pattern in UTF-8 bytes (ST-44).
pub const MAX_PATTERN_BYTES: usize = 1024;

/// Deepest setting pattern parenthesis nesting (ST-44).
pub const MAX_PATTERN_DEPTH: usize = 32;

/// Largest spawn template count (MF-24).
pub const MAX_SPAWN_TEMPLATES: usize = lattice_wasm_runtime::MAX_SPAWN_TEMPLATES;

/// Largest per-instance intent and process-event host queue (WH-54).
pub const PROC_HOST_QUEUE_LEN: usize = lattice_wasm_runtime::PROC_HOST_QUEUE_LEN;

/// Largest pending input bytes per process (PR-45).
pub const PROC_INPUT_QUEUE_MAX_BYTES: usize = lattice_wasm_runtime::PROC_INPUT_QUEUE_MAX_BYTES;

/// Largest output payload per process record (PR-51).
pub const PROC_OUTPUT_CHUNK_MAX_BYTES: usize = lattice_wasm_runtime::PROC_OUTPUT_CHUNK_MAX_BYTES;

/// Largest retained output tail per process journal (PR-53).
pub const PROC_OUTPUT_TAIL_MAX_BYTES: usize = lattice_wasm_runtime::PROC_OUTPUT_TAIL_MAX_BYTES;

/// Process slots in one process journal (LP-31).
pub const PROC_SLOTS: usize = lattice_wasm_runtime::PROC_SLOTS;
