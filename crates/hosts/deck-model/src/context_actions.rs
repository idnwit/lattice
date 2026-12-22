//! Device-local rename prompt and destructive confirmation dialog projections
//! of `docs/specs/ui/07-projects-actions.md` and `docs/specs/ui/01-workspace.md`
//! (PSA-5..PSA-17, WS-55..WS-58).
//!
//! The model stores only device-local presentation facts: the bound target
//! worker, target item, initial label, one host-supplied opaque error code,
//! and per-target in-flight bits. It never mutates `/projects` or `/workspace`
//! optimistically and never invents UI copy.

use std::collections::BTreeSet;

use crate::types::WorkerId;

/// Stable code of PSA-9 / PSA-17 for a project action refused on an unusable link.
pub(crate) const PROJECT_OFFLINE_CODE: &str = "project.offline";
/// Stable code of PSA-9 / PSA-17 for a session action refused on an unusable link.
pub(crate) const SESSION_OFFLINE_CODE: &str = "session.offline";
/// Stable code of PSA-9 / PSA-17 for a tab action refused on an unusable link.
pub(crate) const TAB_OFFLINE_CODE: &str = "tab.offline";

/// Target object of the device-local rename prompt (PSA-5, WS-56).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RenameTarget {
    /// Known project record in `/projects` (PSA-1, PSA-2).
    Project {
        /// Worker-allocated project id.
        id: String,
    },
    /// Confirmed session record in `/workspace` (PSA-3).
    Session {
        /// Worker-allocated session id.
        id: String,
    },
    /// Confirmed tab record in `/workspace` (WS-55, WS-56).
    Tab {
        /// Worker-allocated tab id.
        id: String,
    },
}

impl RenameTarget {
    /// Target object identifier.
    pub fn id(&self) -> &str {
        match self {
            Self::Project { id } | Self::Session { id } | Self::Tab { id } => id,
        }
    }

    /// Stable offline error code of PSA-17 for this target domain.
    pub(crate) const fn offline_code(&self) -> &'static str {
        match self {
            Self::Project { .. } => PROJECT_OFFLINE_CODE,
            Self::Session { .. } => SESSION_OFFLINE_CODE,
            Self::Tab { .. } => TAB_OFFLINE_CODE,
        }
    }
}

/// Device-local rename prompt projection of `docs/specs/ui/07-projects-actions.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameDialogFrame {
    worker: WorkerId,
    target: RenameTarget,
    initial_name: String,
    error: Option<&'static str>,
    pending: bool,
}

impl RenameDialogFrame {
    pub(crate) fn new(
        worker: WorkerId,
        target: RenameTarget,
        initial_name: String,
        error: Option<&'static str>,
        pending: bool,
    ) -> Self {
        Self {
            worker,
            target,
            initial_name,
            error,
            pending,
        }
    }

    /// Worker that owns the renamed object.
    pub const fn worker(&self) -> &WorkerId {
        &self.worker
    }

    /// Target project, session, or tab.
    pub const fn target(&self) -> &RenameTarget {
        &self.target
    }

    /// Current confirmed `name` or `title` used to prefill the prompt (PSA-5).
    pub fn initial_name(&self) -> &str {
        &self.initial_name
    }

    /// Host-supplied stable error code of the last submission, if any (PSA-11).
    pub const fn error(&self) -> Option<&'static str> {
        self.error
    }

    /// Whether a rename submission for this target is in flight (PSA-8).
    pub const fn pending(&self) -> bool {
        self.pending
    }
}

/// Rename prompt surface projection of `docs/specs/ui/07-projects-actions.md`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RenameFrame {
    /// No rename prompt is shown.
    #[default]
    Closed,
    /// The rename prompt is open (PSA-5).
    Dialog(RenameDialogFrame),
}

/// Device-local rename prompt state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum RenameState {
    #[default]
    Closed,
    Dialog {
        worker: WorkerId,
        target: RenameTarget,
        initial_name: String,
        error: Option<&'static str>,
    },
}

impl RenameState {
    pub(crate) fn frame(&self, pending: &BTreeSet<(WorkerId, RenameTarget)>) -> RenameFrame {
        match self {
            Self::Closed => RenameFrame::Closed,
            Self::Dialog {
                worker,
                target,
                initial_name,
                error,
            } => RenameFrame::Dialog(RenameDialogFrame::new(
                worker.clone(),
                target.clone(),
                initial_name.clone(),
                *error,
                pending.contains(&(worker.clone(), target.clone())),
            )),
        }
    }
}

/// Target object of the device-local destructive confirmation dialog (PSA-12, WS-57).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DestructiveTarget {
    /// Remove a confirmed project (`project.remove`).
    Project {
        /// Worker-allocated project id.
        id: String,
    },
    /// Kill a confirmed session (`workspace.session.kill`).
    Session {
        /// Worker-allocated session id.
        id: String,
    },
    /// Close a confirmed tab (`workspace.tab.close`).
    Tab {
        /// Worker-allocated tab id.
        id: String,
    },
    /// Force kill a confirmed tab (`workspace.tab.kill`, WS-60).
    TabKill {
        /// Worker-allocated tab id.
        id: String,
    },
}

impl DestructiveTarget {
    /// Target object identifier.
    pub fn id(&self) -> &str {
        match self {
            Self::Project { id }
            | Self::Session { id }
            | Self::Tab { id }
            | Self::TabKill { id } => id,
        }
    }

    /// Stable offline error code of PSA-17 for this target domain.
    pub(crate) const fn offline_code(&self) -> &'static str {
        match self {
            Self::Project { .. } => PROJECT_OFFLINE_CODE,
            Self::Session { .. } => SESSION_OFFLINE_CODE,
            Self::Tab { .. } | Self::TabKill { .. } => TAB_OFFLINE_CODE,
        }
    }
}

/// Device-local destructive confirmation dialog projection of
/// `docs/specs/ui/07-projects-actions.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestructiveConfirmDialogFrame {
    worker: WorkerId,
    target: DestructiveTarget,
    target_label: String,
    error: Option<&'static str>,
    pending: bool,
}

impl DestructiveConfirmDialogFrame {
    pub(crate) fn new(
        worker: WorkerId,
        target: DestructiveTarget,
        target_label: String,
        error: Option<&'static str>,
        pending: bool,
    ) -> Self {
        Self {
            worker,
            target,
            target_label,
            error,
            pending,
        }
    }

    /// Worker that owns the target object.
    pub const fn worker(&self) -> &WorkerId {
        &self.worker
    }

    /// Target project, session, or tab.
    pub const fn target(&self) -> &DestructiveTarget {
        &self.target
    }

    /// Confirmed display `name` or `title` naming the target item (PSA-12).
    pub fn target_label(&self) -> &str {
        &self.target_label
    }

    /// Host-supplied stable error code of the last failure, if any (PSA-16).
    pub const fn error(&self) -> Option<&'static str> {
        self.error
    }

    /// Whether a removal for this target is in flight or awaiting sync removal (PSA-13, PSA-15).
    pub const fn pending(&self) -> bool {
        self.pending
    }
}

/// Destructive confirmation surface projection of `docs/specs/ui/07-projects-actions.md`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DestructiveConfirmFrame {
    /// No confirmation dialog is shown.
    #[default]
    Closed,
    /// The destructive confirmation dialog is open (PSA-12).
    Dialog(DestructiveConfirmDialogFrame),
}

/// Device-local destructive confirmation dialog state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DestructiveConfirmState {
    #[default]
    Closed,
    Dialog {
        worker: WorkerId,
        target: DestructiveTarget,
        target_label: String,
        error: Option<&'static str>,
    },
}

impl DestructiveConfirmState {
    pub(crate) fn frame(
        &self,
        pending: &BTreeSet<(WorkerId, DestructiveTarget)>,
    ) -> DestructiveConfirmFrame {
        match self {
            Self::Closed => DestructiveConfirmFrame::Closed,
            Self::Dialog {
                worker,
                target,
                target_label,
                error,
            } => DestructiveConfirmFrame::Dialog(DestructiveConfirmDialogFrame::new(
                worker.clone(),
                target.clone(),
                target_label.clone(),
                *error,
                pending.contains(&(worker.clone(), target.clone())),
            )),
        }
    }
}
