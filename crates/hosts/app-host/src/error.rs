//! Stable app-host error taxonomy.

use lattice_sync_owner::OwnerError;
use lattice_sync_state::SyncStateError;
use lattice_wasm_engine::WasmEngineError;
use thiserror::Error;

use crate::reconcile::{CloseRefusal, CreateRefusal};

/// Failure of package registration, instance start, or host-owned sync mediation.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum AppHostError {
    /// The application id is already registered.
    #[error("app package `{app_id}` is already registered")]
    DuplicatePackage {
        /// Canonical application id.
        app_id: String,
    },
    /// Package metadata cannot be projected into the v1 directory.
    #[error("invalid app package `{app_id}`: {reason}")]
    InvalidPackage {
        /// Supplied application id.
        app_id: String,
        /// Stable machine-readable rejection reason.
        reason: &'static str,
    },
    /// No package exists for the requested application id.
    #[error("unknown app package `{app_id}`")]
    UnknownPackage {
        /// Requested application id.
        app_id: String,
    },
    /// The instance id is already live in this host.
    #[error("instance `{iid}` already exists")]
    DuplicateInstance {
        /// Instance id encoding.
        iid: String,
    },
    /// No instance with this id exists in this host.
    #[error("instance `{iid}` does not exist")]
    UnknownInstance {
        /// Instance id encoding.
        iid: String,
    },
    /// The `/instances` directory already carries `IDIR_MAX_INSTANCES` entries.
    #[error("instance directory is at the IDIR_MAX_INSTANCES bound")]
    TooManyInstances,
    /// Runner bytes failed canonical state decoding or schema validation.
    #[error("runner state is not valid canonical schema state: {0}")]
    InvalidStateEncoding(#[source] SyncStateError),
    /// Post-load recovery bytes differ from the committed input bytes (WH-4).
    #[error("post-load recovery state differs from committed state")]
    RecoveryMismatch,
    /// A 1.1.0 `state-delta` batch is invalid or does not reproduce the
    /// validated post-transaction state (WH-52).
    #[error("runner state delta is invalid")]
    InvalidStateDelta,
    /// A runner invocation or ordering hook failed.
    #[error("runner failure: {0}")]
    Runner(#[source] WasmEngineError),
    /// Owner registration or atomic commit failed.
    #[error("sync owner failure: {0}")]
    Owner(#[source] OwnerError),
    /// The `/instances` stream family is written by the host alone.
    #[error("stream `{name}` is reserved for the instance directory and state")]
    ReservedStream {
        /// Requested stream name.
        name: String,
    },
    /// The creation-fact store write failed (IDR-3, IDR-11, IDR-12).
    #[error("the instance creation-fact store write failed")]
    CreationStore,
    /// Restoring the previous creation facts failed after a directory
    /// commit failure (IDR-18).
    #[error("the instance creation-fact store rollback failed")]
    CreationStoreRollback,
    /// A live pane-mode instance could not produce valid creation facts.
    #[error("invalid instance creation fact")]
    CreationFactInvalid,
    /// No live process-daemon journal snapshot was available to recover a
    /// process-using runner (IDR-28).
    #[error("the process journal snapshot is unavailable")]
    ProcessRecoveryUnavailable,
}

impl AppHostError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::DuplicatePackage { .. } => "app_host.duplicate_package",
            Self::InvalidPackage { reason, .. } => reason,
            Self::UnknownPackage { .. } => "app_host.unknown_package",
            Self::DuplicateInstance { .. } => "app_host.duplicate_instance",
            Self::UnknownInstance { .. } => "app_host.unknown_instance",
            Self::TooManyInstances => "app_host.too_many_instances",
            Self::InvalidStateEncoding(_) | Self::RecoveryMismatch | Self::InvalidStateDelta => {
                "invalid-encoding"
            }
            Self::Runner(error) => error.code(),
            Self::Owner(error) => error.code(),
            Self::ReservedStream { .. } => "app_host.reserved_stream",
            Self::CreationStore => "app_host.creation_store",
            Self::CreationStoreRollback => "app_host.creation_store_rollback",
            Self::CreationFactInvalid => "app_host.invalid_creation_fact",
            Self::ProcessRecoveryUnavailable => "app_host.process_recovery",
        }
    }

    /// Whether the failure is a guest runner transaction failure that charges
    /// the consecutive runner failure count.
    pub(crate) fn charges_runner_failure(&self) -> bool {
        match self {
            Self::InvalidStateEncoding(_) | Self::RecoveryMismatch | Self::InvalidStateDelta => {
                true
            }
            Self::Runner(error) => error.failure_class().is_some(),
            Self::Owner(_)
            | Self::DuplicatePackage { .. }
            | Self::InvalidPackage { .. }
            | Self::UnknownPackage { .. }
            | Self::TooManyInstances
            | Self::DuplicateInstance { .. }
            | Self::UnknownInstance { .. }
            | Self::ReservedStream { .. }
            | Self::CreationStore
            | Self::CreationStoreRollback
            | Self::CreationFactInvalid
            | Self::ProcessRecoveryUnavailable => false,
        }
    }
}

/// Failure of an explicit pane-mode close.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CloseError {
    /// The close is refused per IR-10 or IR-14.
    #[error("instance close refused: {0:?}")]
    Refused(CloseRefusal),
    /// The `closing` record could not commit, so the instance is unchanged.
    #[error(transparent)]
    Host(AppHostError),
}

/// Failure of an explicit pane-mode create.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CreateError {
    /// A check of IR-20 refused the create.
    #[error("instance create refused: {0:?}")]
    Refused(CreateRefusal),
    /// The host could not create the instance, so none exists.
    #[error(transparent)]
    Host(AppHostError),
}
