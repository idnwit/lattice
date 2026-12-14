//! Durable pane-mode creation facts and the host's persistence port of
//! `docs/specs/app_sdk/11-instance-recovery.md` (IDR-1, IDR-3).

use std::num::NonZeroU64;

use lattice_app_package::{InstanceMode, PackageId};
use lattice_wasm_runtime::is_valid_app_id;
use lattice_workspace::{
    IDIR_MAX_APP_BYTES, IDIR_MAX_PACKAGE_BYTES, IDIR_MAX_PARAMS_BYTES, InstanceId,
};
use thiserror::Error;

use crate::package::DesiredPackage;
use crate::reconcile::ProjectId;

/// Creation facts of one live pane-mode instance (IDR-1).
///
/// Fields are private and validated by [`CreationFact::try_new`]; a pane
/// instance always binds exactly one project (IM-8) and uses pane mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationFact {
    iid: InstanceId,
    app_id: String,
    package_id: String,
    mode: InstanceMode,
    project: ProjectId,
    params: String,
}

impl CreationFact {
    /// Validates the creation facts of one pane-mode instance.
    ///
    /// # Errors
    ///
    /// [`CreationFactError`] when the mode is not `pane`, the application id
    /// is not a canonical PM-7 id, the package id is not a PKR-4 id, or a
    /// bounded field exceeds its directory bound.
    pub fn try_new(
        iid: InstanceId,
        app_id: String,
        package_id: String,
        mode: InstanceMode,
        project: ProjectId,
        params: String,
    ) -> Result<Self, CreationFactError> {
        if mode != InstanceMode::Pane {
            return Err(CreationFactError);
        }
        if !is_valid_app_id(&app_id) || app_id.len() > IDIR_MAX_APP_BYTES {
            return Err(CreationFactError);
        }
        if PackageId::parse(&package_id).is_err() || package_id.len() > IDIR_MAX_PACKAGE_BYTES {
            return Err(CreationFactError);
        }
        if params.len() > IDIR_MAX_PARAMS_BYTES {
            return Err(CreationFactError);
        }
        Ok(Self {
            iid,
            app_id,
            package_id,
            mode,
            project,
            params,
        })
    }

    /// The stable instance id (ID-35).
    pub const fn iid(&self) -> &InstanceId {
        &self.iid
    }

    /// The canonical application id.
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    /// The opaque package identifier the instance runs.
    pub fn package_id(&self) -> &str {
        &self.package_id
    }

    /// The instance mode; always `pane` for a stored fact (IDR-1).
    pub const fn mode(&self) -> InstanceMode {
        self.mode
    }

    /// The bound project id (IM-8).
    pub const fn project(&self) -> &ProjectId {
        &self.project
    }

    /// The canonical create parameters; empty in v1 (ID-30).
    pub fn params(&self) -> &str {
        &self.params
    }
}

/// Why a creation fact failed validation.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("invalid instance creation fact")]
pub struct CreationFactError;

/// Failure of one creation-fact store write (IDR-3).
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("the instance creation-fact store write failed")]
pub struct FactStoreError;

/// Persistence port the host uses before every `/instances` delta that
/// changes a pane-mode creation fact (IDR-3, IDR-11, IDR-12).
///
/// The implementation lives in the worker runtime's durable store; the host
/// calls it synchronously from its single owner.
pub trait CreationFactSink {
    /// Atomically replaces the stored live pane-mode facts with `facts`.
    ///
    /// # Errors
    ///
    /// [`FactStoreError`] when the bounded atomic write fails.
    fn write_facts(&self, facts: &[CreationFact]) -> Result<(), FactStoreError>;
}

/// Resolution of one stored pane-mode instance at restart (IDR-4, IDR-5).
pub enum PaneRestore {
    /// The recorded package is available and matches; start on it under a
    /// fresh state-stream incarnation.
    Start {
        /// The worker wiring of the recorded package.
        package: Box<DesiredPackage>,
        /// Fresh nonzero incarnation of `/instances/<iid>/state` (ID-37).
        incarnation: NonZeroU64,
    },
    /// The recorded package or project is unavailable; enter phase `failed`.
    Failed,
}
