use thiserror::Error;

use lattice_sync_state::SyncStateError;

/// Owner engine failures.
///
/// Registration and apply failures are caller-visible owner errors. Channel
/// protocol violations instead produce [`crate::OwnerOutput::Reset`], because
/// they are peer behavior rather than local operation failures.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum OwnerError {
    /// The stream name violates SP-83, SP-84, or SP-85.
    #[error("invalid stream name")]
    InvalidStreamName,
    /// A live stream incarnation must be nonzero (SP-100).
    #[error("stream incarnation must be nonzero")]
    ZeroIncarnation,
    /// The stream name is already live on this owner.
    #[error("stream name is already live")]
    DuplicateStream,
    /// The incarnation was already retired for this stream name (SP-73).
    #[error("stream incarnation was already retired for this name")]
    IncarnationReuse,
    /// The initial state tree is invalid for the stream registry.
    #[error("invalid initial state: {0}")]
    InvalidInitialState(#[source] SyncStateError),
    /// The named stream is not registered.
    #[error("unknown stream")]
    UnknownStream,
    /// The op batch failed validation or atomic apply.
    #[error("invalid op batch: {0}")]
    InvalidBatch(#[source] SyncStateError),
    /// The canonical encoded op batch leaves no frame headroom.
    #[error("encoded op batch is {len} bytes, over the frame-safe bound")]
    OpsTooLarge {
        /// Canonical encoded batch length in bytes.
        len: usize,
    },
    /// The canonical encoded snapshot exceeds `MAX_SNAPSHOT_BYTES`.
    #[error("snapshot payload is {len} bytes, over MAX_SNAPSHOT_BYTES")]
    SnapshotTooLarge {
        /// Canonical encoded state length in bytes.
        len: usize,
    },
    /// A journal append did not use the next contiguous sequence number.
    #[error("journal append sequence is not contiguous")]
    JournalSequence,
    /// The stream sequence space is exhausted.
    #[error("stream sequence space exhausted")]
    SequenceExhausted,
}

impl OwnerError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidStreamName => "sync_owner.invalid_stream_name",
            Self::ZeroIncarnation => "sync_owner.zero_incarnation",
            Self::DuplicateStream => "sync_owner.duplicate_stream",
            Self::IncarnationReuse => "sync_owner.incarnation_reuse",
            Self::InvalidInitialState(_) => "sync_owner.invalid_initial_state",
            Self::UnknownStream => "sync_owner.unknown_stream",
            Self::InvalidBatch(_) => "sync_owner.invalid_batch",
            Self::OpsTooLarge { .. } => "sync_owner.ops_too_large",
            Self::SnapshotTooLarge { .. } => "sync_owner.snapshot_too_large",
            Self::JournalSequence => "sync_owner.journal_sequence",
            Self::SequenceExhausted => "sync_owner.sequence_exhausted",
        }
    }
}
