/// Protocol version spoken by `Hello` in v1.
pub const PROTOCOL_VERSION: u16 = 1;

/// Fixed journal id width: 16 raw `iid` bytes.
pub const JOURNAL_ID_BYTES: usize = 16;

/// Largest `Open` budget accepted (LP-24): 256 MiB.
pub const PROC_JOURNAL_BUDGET_MAX: u64 = 268_435_456;

/// Smallest `Open` budget accepted (LP-24): 144 KiB.
pub const PROC_MIN_JOURNAL_BUDGET: u64 = 147_456;

/// Largest `Open` meta byte sequence (LP-24): 64 KiB.
pub const PROC_MAX_META_BYTES: usize = 65_536;

/// Process slots per journal, exited ones included until `Drop` (LP-31).
pub const PROC_SLOTS: usize = 64;

/// Largest PTY column count of a `Size`.
pub const MAX_PTY_COLS: u16 = 4096;

/// Largest PTY row count of a `Size`.
pub const MAX_PTY_ROWS: u16 = 4096;

/// Longest template name accepted (PR-41).
pub const MAX_SPAWN_NAME_BYTES: usize = 64;

/// Most argv entries accepted in one spawn template (PR-41).
pub const MAX_SPAWN_ARGS: usize = 256;

/// Longest argv entry accepted in one spawn template (PR-41).
pub const MAX_SPAWN_ARG_BYTES: usize = 4096;

/// Smallest accepted signal number (Linux `SIGHUP`).
pub const SIGNAL_MIN: i32 = 1;

/// Largest accepted signal number (Linux `SIGRTMAX`).
pub const SIGNAL_MAX: i32 = 64;
