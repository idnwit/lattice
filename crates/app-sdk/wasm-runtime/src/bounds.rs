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
};
