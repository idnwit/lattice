#![doc = include_str!("../README.md")]

mod engine;
mod error;
mod types;

pub use engine::Replica;
pub use error::ReplicaError;
pub use types::{Phase, ReplicaConfig, ReplicaInput, ReplicaOutput, ResumePoint};

/// Maximum consecutive resync attempts on one channel before the stream
/// fails for the replica (SP-67, SP-112).
///
/// The counter resets when a snapshot applies successfully and on every
/// fresh channel, because attempts are bounded per channel.
pub const RESYNC_MAX_ATTEMPTS: u32 = 3;

/// Largest accepted snapshot payload in bytes: 1 MiB minus 64 bytes of
/// conservative postcard `SyncMessage` envelope headroom inside the RPC
/// `MAX_FRAME_LEN` (SP-30). A larger received snapshot is corruption and
/// desyncs, never a channel reset.
///
/// The same spec constant is defined in `lattice-sync-owner`; the two
/// crates share no dependency edge, so each owns its copy.
pub const MAX_SNAPSHOT_BYTES: usize = 1_048_512;

#[cfg(test)]
mod tests;
