//! Create-project dialog projection and validated submit fields of
//! `docs/specs/ui/07-projects.md` (PS-8..PS-12).
//!
//! The model stores only device-local presentation facts: the dialog target
//! worker, the host-supplied opaque error code, and the in-flight bit. It
//! never validates folders, never creates a project record, and never emits
//! copy.

use std::collections::BTreeSet;

use lattice_workspace::{PRJ_MAX_FOLDER_BYTES, PRJ_MAX_NAME_BYTES, ProjectError};

use crate::types::WorkerId;

/// Validated name and folder fields of the create-project dialog (PS-8).
///
/// Only the field bounds of PJR-9 rows 2 and 3 are checked here, so the
/// request always fits its wire bounds. Empty names, relative folders,
/// existence, roots, and duplicates stay worker-owned per PS-12 and
/// 14-project-rpc.md.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectCreateFields {
    name: String,
    folder: String,
}

impl ProjectCreateFields {
    /// Builds fields within the name and folder bounds of 14-project-rpc.
    ///
    /// # Errors
    ///
    /// [`ProjectError::BoundsExceeded`] when the name exceeds
    /// `PRJ_MAX_NAME_BYTES` or the folder exceeds `PRJ_MAX_FOLDER_BYTES`.
    pub fn try_new(
        name: impl Into<String>,
        folder: impl Into<String>,
    ) -> Result<Self, ProjectError> {
        let name = name.into();
        let folder = folder.into();
        if name.len() > PRJ_MAX_NAME_BYTES || folder.len() > PRJ_MAX_FOLDER_BYTES {
            return Err(ProjectError::BoundsExceeded);
        }
        Ok(Self { name, folder })
    }

    /// Requested display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Requested folder on the worker.
    pub fn folder(&self) -> &str {
        &self.folder
    }
}

/// Create-project dialog projection of `docs/specs/ui/07-projects.md`.
///
/// The error slot carries one opaque stable error code supplied by the host;
/// the model never parses, produces, or interprets it. `pending` is
/// device-local: it reflects the in-flight submission of this dialog's own
/// worker, which survives closing and reopening that dialog (PS-25..PS-35).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectCreateDialogFrame {
    worker: WorkerId,
    worker_title: String,
    error: Option<&'static str>,
    pending: bool,
}

impl ProjectCreateDialogFrame {
    pub(crate) fn new(
        worker: WorkerId,
        worker_title: String,
        error: Option<&'static str>,
        pending: bool,
    ) -> Self {
        Self {
            worker,
            worker_title,
            error,
            pending,
        }
    }

    /// Worker the project is created on (PS-9).
    pub const fn worker(&self) -> &WorkerId {
        &self.worker
    }

    /// Display title of the worker the project is created on (PS-9).
    pub fn worker_title(&self) -> &str {
        &self.worker_title
    }

    /// Host-supplied stable error code of the last submission, if any.
    pub const fn error(&self) -> Option<&'static str> {
        self.error
    }

    /// Whether a submission is in flight and the dialog waits for its outcome.
    pub const fn pending(&self) -> bool {
        self.pending
    }
}

/// Create-project surface projection of `docs/specs/ui/07-projects.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectCreateFrame {
    /// No create-project dialog is shown.
    Closed,
    /// The centered create-project dialog is open (PS-8).
    Dialog(ProjectCreateDialogFrame),
}

/// Device-local create-project dialog state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ProjectCreateState {
    /// No dialog.
    #[default]
    Closed,
    /// Dialog open for one named worker, optionally carrying one host-supplied
    /// stable error code of the last submission.
    Dialog {
        /// Worker the project is created on (PS-9).
        worker: WorkerId,
        /// Display title of that worker.
        worker_title: String,
        /// Opaque stable error code.
        error: Option<&'static str>,
    },
}

impl ProjectCreateState {
    /// Projects the state with the per-worker in-flight set.
    pub(crate) fn frame(&self, pending: &BTreeSet<WorkerId>) -> ProjectCreateFrame {
        match self {
            Self::Closed => ProjectCreateFrame::Closed,
            Self::Dialog {
                worker,
                worker_title,
                error,
            } => ProjectCreateFrame::Dialog(ProjectCreateDialogFrame::new(
                worker.clone(),
                worker_title.clone(),
                *error,
                pending.contains(worker),
            )),
        }
    }
}
