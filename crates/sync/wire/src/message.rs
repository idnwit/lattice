use serde::{Deserialize, Serialize};

/// Channel message envelope of the sync protocol (SP-86): variant order and
/// per-variant field order are normative byte-for-byte.
///
/// `payload` and `ops` are opaque bytes at this layer; their canonical
/// encoding is owned by `docs/specs/core/04-sync-state.md` and decoded by
/// `lattice-sync-state`, never by this crate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncMessage {
    /// Channel open, replica → owner; exactly one per channel (SP-57).
    Hello {
        /// Stream name per SP-83, SP-84, and SP-85.
        stream: String,
        /// Retained incarnation, `0` when none is confirmed (SP-98).
        incarnation: u64,
        /// Schema version of the stream family.
        schema_version: u32,
        /// Highest contiguous applied seq in `incarnation`, `0` = nothing applied.
        last_seq: u64,
    },
    /// Complete state at `seq`, owner → replica; always acceptable (SP-35, SP-99).
    Snapshot {
        /// Owner tip at emission (SP-61).
        seq: u64,
        /// Owner's current stream incarnation at emission (SP-95).
        incarnation: u64,
        /// Canonical encoding of the state tree, opaque here (SP-87).
        payload: Vec<u8>,
    },
    /// One batch of ops, owner → replica, consecutive seq per stream (SP-6).
    Delta {
        /// Sequence number of this batch.
        seq: u64,
        /// Canonical encoding of the op batch, opaque here (SP-87).
        ops: Vec<u8>,
    },
    /// Desync declaration, replica → owner; requests a fresh snapshot.
    Resync,
}
