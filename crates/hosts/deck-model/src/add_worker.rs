//! Add-worker surface projections of `docs/specs/ui/09-add-worker.md`.
//!
//! These types carry presentation facts only. Validation, pairing error
//! classes, the pin, clipboard writes, the clock, and all copy belong to the
//! deck host and adapter.

use std::time::Instant;

/// What the open dialog is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AddWorkerPhase {
    /// Waiting for the pair info.
    #[default]
    Idle,
    /// One attempt is in flight (AW-10, AW-19).
    Connecting {
        /// The worker's name, empty until the host reported it.
        worker_title: String,
        /// When the attempt is given up, once the host reported it.
        deadline: Option<Instant>,
    },
    /// The last attempt failed; the dialog keeps the pasted text (AW-16).
    Failed {
        /// Opaque stable error code supplied by the host.
        code: &'static str,
    },
}

/// Projection of the open add-worker dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddWorkerDialogFrame {
    phase: AddWorkerPhase,
}

impl AddWorkerDialogFrame {
    /// What the dialog is doing.
    pub const fn phase(&self) -> &AddWorkerPhase {
        &self.phase
    }

    /// Whether an attempt is in flight and the dialog refuses another.
    pub const fn connecting(&self) -> bool {
        matches!(self.phase, AddWorkerPhase::Connecting { .. })
    }
}

/// Add-worker surface projection of `docs/specs/ui/09-add-worker.md`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AddWorkerFrame {
    /// No add-worker surface is shown.
    #[default]
    Closed,
    /// The centered dialog is open (AW-3).
    Dialog(AddWorkerDialogFrame),
}

impl AddWorkerFrame {
    pub(crate) const fn dialog(phase: AddWorkerPhase) -> Self {
        Self::Dialog(AddWorkerDialogFrame { phase })
    }

    pub(crate) fn phase_mut(&mut self) -> Option<&mut AddWorkerPhase> {
        match self {
            Self::Closed => None,
            Self::Dialog(dialog) => Some(&mut dialog.phase),
        }
    }
}
