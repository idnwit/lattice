#![doc = include_str!("../README.md")]

mod engine;
mod error;
mod journal;
mod pending;
mod types;

pub use engine::Owner;
pub use error::OwnerError;
pub use journal::{JournalStore, MemoryJournal};
pub use types::{ChannelId, OwnerInput, OwnerOutput, StreamSpec};

/// Maximum deltas retained per stream for journal resume.
///
/// 1024 gives ample reconnect coverage for interactive streams while keeping
/// catchup enumeration small and deterministic.
pub const JOURNAL_LEN: usize = 1024;

/// Maximum sum of canonical encoded ops payload bytes retained per stream.
///
/// Four MiB bounds journal memory independently of batch count; accounting
/// excludes sequence numbers and container overhead exactly as SP-102 states.
pub const JOURNAL_BYTES: usize = 4 * 1024 * 1024;

/// Maximum live messages queued for one replica.
///
/// Live queues are short because a replica that falls far behind can always
/// resync to a snapshot; 256 messages is generous for transient backpressure.
pub const REPLICA_QUEUE_LEN: usize = 256;

/// Maximum canonical ops payload bytes in the live queue of one replica.
///
/// One MiB bounds memory as well as message count. Catchup needs no separate
/// byte constant because it materializes only entries already bounded by the
/// per-stream journal (SP-68).
pub const REPLICA_QUEUE_BYTES: usize = 1024 * 1024;

/// Maximum canonical snapshot payload bytes.
///
/// This is 1 MiB minus 64 bytes. The 64-byte reserve is conservative postcard
/// `SyncMessage` envelope headroom, so a snapshot frame always fits the RPC
/// `MAX_FRAME_LEN` of 1,048,576 bytes.
pub const MAX_SNAPSHOT_BYTES: usize = 1_048_512;

#[cfg(test)]
mod tests;
