use thiserror::Error;

use lattice_sync_state::SyncStateError;

/// Replica construction failures.
///
/// Peer protocol violations are never local errors: they produce
/// [`crate::ReplicaOutput::Reset`], [`crate::ReplicaOutput::Send`] of a
/// `resync`, or [`crate::ReplicaOutput::Failed`]. Only invalid constructor
/// input is an error here.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ReplicaError {
    /// The stream name violates SP-83, SP-84, or SP-85.
    #[error("invalid stream name")]
    InvalidStreamName,
    /// A confirmed incarnation must be nonzero (SP-100).
    #[error("confirmed incarnation must be nonzero")]
    ZeroIncarnation,
    /// The confirmed state tree is invalid for the stream registry.
    #[error("invalid confirmed state: {0}")]
    InvalidConfirmedState(#[source] SyncStateError),
}

impl ReplicaError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidStreamName => "sync_replica.invalid_stream_name",
            Self::ZeroIncarnation => "sync_replica.zero_incarnation",
            Self::InvalidConfirmedState(_) => "sync_replica.invalid_confirmed_state",
        }
    }
}
