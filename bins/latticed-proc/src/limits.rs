/// Client socket read chunk.
pub(crate) const READ_CHUNK_BYTES: usize = 64 * 1024;

/// `PROC_MAX_CLIENT_BUF_BYTES`: per-client fanout buffer pause threshold
/// (LP-27). Fan-out stops filling a client buffer at this size.
pub(crate) const PROC_MAX_CLIENT_BUF_BYTES: usize = 256 * 1024;

/// `PROC_MAX_CLIENT_REPLY_BYTES`: unread reply disconnect threshold (LP-27).
/// A client whose queued, unread replies pass this size is disconnected.
pub(crate) const PROC_MAX_CLIENT_REPLY_BYTES: usize = 4 * 1024 * 1024;

/// Poll interval while any child lives (LP-37): at least every 50 ms.
pub(crate) const REAP_INTERVAL_MS: u64 = 50;

/// Chunks drained from a PTY when its child exits (LP-36).
pub(crate) const DRAIN_ROUNDS: usize = 64;

/// Chunks read from a PTY per poll event.
pub(crate) const PTY_READ_ROUNDS: usize = 16;

/// Output pump/flush rounds per loop iteration before yielding to `poll`.
pub(crate) const OUTPUT_ROUNDS: usize = 16;
