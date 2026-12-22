/// Largest state byte sequence in runner or viewer `load` and runner
/// `state`.
///
/// The value is the repository's verified `MAX_SNAPSHOT_BYTES` of
/// 1,048,512 minus exactly [`ENVELOPE_HEADROOM_BYTES`], satisfying WA-8
/// with no unused snapshot-space slack.
pub const MAX_STATE_BYTES: usize = 1_048_448;

/// Largest intent or action payload byte sequence.
pub const MAX_INTENT_BYTES: usize = 65_536;

/// Largest create-parameter byte sequence in `init`.
///
/// Schema/ABI v1 still requires exactly zero parameter bytes; this bound
/// reserves the later additive encoding space.
pub const MAX_PARAMS_BYTES: usize = 4096;

/// Largest guest-facing final action segment in `intent` or `action`.
pub const MAX_METHOD_BYTES: usize = 256;

/// Largest error string in a WIT result or [`crate::IntentResult`].
pub const MAX_ERROR_BYTES: usize = 4096;

/// Largest action list returned by one viewer `handle` call.
pub const MAX_ACTIONS: usize = 64;

/// Postcard envelope headroom of the WH-10 root-set op batch (WA-15).
pub const ENVELOPE_HEADROOM_BYTES: usize = 64;

/// Largest linear memory of one component instance (WR-23).
pub const MAX_GUEST_MEMORY_BYTES: usize = 64 * 1024 * 1024;

/// Deterministic fuel budget of one export invocation (WR-23).
pub const MAX_CALL_FUEL: u64 = 1_000_000_000;

/// Wall-clock backstop of one export invocation in milliseconds (WR-23).
pub const MAX_CALL_TIME_MS: u64 = 1000;

/// Re-instantiation budget for consecutive runner transaction failures.
pub const MAX_CONSECUTIVE_RUNNER_FAILURES: u32 = 3;

/// Cumulative trap budget of one logical viewer component instance.
pub const MAX_VIEWER_TRAPS: u32 = 3;

/// Largest canonical `SettingsSnapshot` byte sequence (ST-37, WA-23).
pub const MAX_SETTINGS_SNAPSHOT_BYTES: usize = 65_536;

/// Largest effect payload byte sequence (EF-26, WA-23).
pub const MAX_EFFECT_PAYLOAD_BYTES: usize = 65_536;

/// Largest app query response payload fitting one RPC frame (WA-23, WH-66).
pub const MAX_QUERY_RESPONSE_BYTES: usize = 1_048_448;

/// Largest canonical instance state snapshot accepted by sync (WA-23).
pub const MAX_SNAPSHOT_BYTES: usize = 1_048_512;

/// Largest terminal PTY column count (PR-40).
pub const MAX_PTY_COLS: u16 = 512;

/// Largest terminal PTY row count (PR-40).
pub const MAX_PTY_ROWS: u16 = 256;

/// Largest spawn template count per manifest (MF-24, PR-41).
pub const MAX_SPAWN_TEMPLATES: usize = 16;

/// Largest spawn template name in bytes (PR-41).
pub const MAX_SPAWN_NAME_BYTES: usize = 64;

/// Largest argument count of one spawn template (PR-41).
pub const MAX_SPAWN_ARGS: usize = 64;

/// Largest argument byte length of one spawn template (PR-41).
pub const MAX_SPAWN_ARG_BYTES: usize = 4096;

/// Largest environment entry count of one spawn template (PR-41).
pub const MAX_SPAWN_ENV_VARS: usize = 64;

/// Largest environment entry byte length of one spawn template (PR-41).
pub const MAX_SPAWN_ENV_BYTES: usize = 4096;

/// Largest output chunk of one process event (PR-51).
pub const PROC_OUTPUT_CHUNK_MAX_BYTES: usize = 16_384;

/// Largest retained output tail of one process journal (PR-53).
pub const PROC_OUTPUT_TAIL_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Largest canonical encoded process event (PR-40, PR-51, WA-23).
pub const MAX_PROCESS_EVENT_BYTES: usize = 32_768;

/// Largest pending input bytes per process (PR-45).
pub const PROC_INPUT_QUEUE_MAX_BYTES: usize = 65_536;

/// Queue room a `process-event` write leaves for typed input (PR-45).
pub const PROC_INPUT_RESERVE_BYTES: usize = 16_384;

/// Largest per-instance intent and process-event host queue (WH-54).
pub const PROC_HOST_QUEUE_LEN: usize = 64;

/// Process slots in one process journal, exited ones included (LP-31).
pub const PROC_SLOTS: usize = 64;

/// Largest manifest query action count (MF-30).
pub const MAX_MANIFEST_QUERIES: usize = 64;

/// Largest setting name or enum value entry in bytes (ST-8, ST-31).
pub const MAX_SETTING_NAME_BYTES: usize = 64;

/// Largest setting title or description in bytes (ST-31).
pub const MAX_SETTING_TEXT_BYTES: usize = 1024;

/// Largest enum values list of one setting (ST-31).
pub const MAX_SETTING_VALUES: usize = 64;

/// Largest encoded `RelPath` in bytes (FS-33).
pub const RELPATH_MAX_BYTES: usize = 4096;

/// Largest directory listing entry count (FS-17).
pub const DIR_LISTING_MAX_ENTRIES: usize = 1024;

/// Largest single `read_text` result in bytes (FS-18).
pub const TEXT_READ_MAX_BYTES: usize = 1_048_576;

/// Largest etag token in bytes (FS-34).
pub const MAX_ETAG_BYTES: usize = 256;

/// Largest declared capability resource target in bytes (PERM-12).
pub const CAPABILITY_TARGET_MAX_BYTES: usize = 4096;

/// Largest canonical network host text in bytes (NET-8).
pub const NET_HOST_MAX_BYTES: usize = 253;

/// Largest canonical capability resource list per capability (PERM-12).
pub const MAX_CAPABILITY_RESOURCES: usize = 64;

/// Largest transfer chunk of one async `fs` or `net` read or write (FS-44).
pub const MAX_TRANSFER_CHUNK_BYTES: usize = 65_536;

/// Largest accepted atomic `write-file` payload (FS-40).
pub const WRITE_MAX_BYTES: usize = 1_048_576;

/// Largest open filesystem or network handle count per instance (FS-45).
pub const MAX_OPEN_HANDLES: usize = 64;

/// Lowest permitted `min_interval_ms` and `tick_interval_ms` (TIMER-5, MF-62).
pub const TIMER_MIN_INTERVAL_FLOOR_MS: u64 = 100;

/// Default maximum concurrent sleeps per instance (TIMER-6, MF-63).
pub const TIMER_DEFAULT_MAX_ACTIVE: u32 = 16;

// Verified in `lattice-sync-owner` and `lattice-sync-replica`: 1 MiB minus
// the sync envelope reserve. It is repeated inside this compile-time assertion
// only because the sync crates intentionally own duplicate copies today.
const VERIFIED_MAX_SNAPSHOT_BYTES: usize = 1_048_512;

const _: () = {
    assert!(
        MAX_STATE_BYTES + ENVELOPE_HEADROOM_BYTES <= VERIFIED_MAX_SNAPSHOT_BYTES,
        "WA-8: state bytes plus the root-op envelope must fit one snapshot"
    );
    assert!(
        ENVELOPE_HEADROOM_BYTES == 64,
        "WA-15 fixes exactly 64 bytes"
    );
    assert!(
        MAX_METHOD_BYTES > 0,
        "an action segment must be representable"
    );
    assert!(MAX_ACTIONS > 0, "one action must be representable");
    assert!(MAX_GUEST_MEMORY_BYTES > 0, "guest memory must be nonzero");
    assert!(MAX_CALL_FUEL > 0, "fuel must be nonzero");
    assert!(MAX_CALL_TIME_MS > 0, "time limit must be nonzero");
    assert!(MAX_STATE_BYTES <= MAX_SNAPSHOT_BYTES, "state fits snapshot");
    assert!(
        MAX_QUERY_RESPONSE_BYTES <= MAX_SNAPSHOT_BYTES,
        "query response fits a frame like a snapshot"
    );
    assert!(
        PROC_OUTPUT_CHUNK_MAX_BYTES < MAX_PROCESS_EVENT_BYTES,
        "a max output chunk fits its process event envelope"
    );
    assert!(
        MAX_PROCESS_EVENT_BYTES < 1_048_576,
        "a process event fits one RPC frame"
    );
    assert!(
        MAX_EFFECT_PAYLOAD_BYTES <= MAX_STATE_BYTES,
        "effect payload is bounded well below one frame"
    );
    assert!(
        MAX_SETTINGS_SNAPSHOT_BYTES < MAX_STATE_BYTES,
        "settings snapshot fits one state-sized frame"
    );
    assert!(MAX_PTY_COLS >= 1 && MAX_PTY_ROWS >= 1, "PTY size nonzero");
    assert!(MAX_MANIFEST_QUERIES > 0, "one query must be representable");
    assert!(RELPATH_MAX_BYTES > 0, "relpath must be representable");
    assert!(
        DIR_LISTING_MAX_ENTRIES > 0,
        "one directory entry must be representable"
    );
    assert!(
        TEXT_READ_MAX_BYTES > 0,
        "one text read must be representable"
    );
    assert!(MAX_ETAG_BYTES > 0, "one etag must be representable");
    assert!(CAPABILITY_TARGET_MAX_BYTES > 0, "a capability target fits");
    assert!(
        CAPABILITY_TARGET_MAX_BYTES >= RELPATH_MAX_BYTES,
        "fs target fits"
    );
    assert!(NET_HOST_MAX_BYTES > 0, "a host name fits");
    assert!(MAX_CAPABILITY_RESOURCES > 0, "one capability resource fits");
    assert!(MAX_TRANSFER_CHUNK_BYTES > 0, "one transfer chunk fits");
    assert!(WRITE_MAX_BYTES > 0, "one atomic write fits");
    assert!(MAX_OPEN_HANDLES > 0, "one handle fits");
    assert!(
        TIMER_MIN_INTERVAL_FLOOR_MS == 100,
        "timer floor is fixed at 100 ms"
    );
    assert!(TIMER_DEFAULT_MAX_ACTIVE > 0, "at least one active sleep");
};
