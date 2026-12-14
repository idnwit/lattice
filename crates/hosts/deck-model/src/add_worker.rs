//! Add-worker surface projections of `docs/specs/ui/09-add-worker.md`.
//!
//! These types carry presentation facts only. Validation, pairing error
//! classes, atomic pin writes, live application, clipboard writes, and all
//! copy belong to the deck host and adapter.

use crate::types::WorkerId;

/// Paste-dialog projection of the add-worker surface.
///
/// The error slot carries one opaque stable validation or config error code
/// supplied by the host; the model never parses, produces, or interprets it.
/// `pending` is device-local: it reflects the single in-flight submission,
/// which survives closing and reopening the surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddWorkerDialogFrame {
    error: Option<&'static str>,
    pending: bool,
}

impl AddWorkerDialogFrame {
    pub(crate) const fn new(error: Option<&'static str>, pending: bool) -> Self {
        Self { error, pending }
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

/// Result-surface projection of the add-worker surface (AW-7, AW-10, AW-12).
///
/// Every field is presentation data supplied by the host; the model never
/// parses pairing payloads and never invents copy. The typed worker id lets
/// the adapter correlate the result with that worker's rail/link projection;
/// the title remains display-only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddWorkerResultFrame {
    worker: WorkerId,
    worker_title: String,
    deck_payload: String,
}

impl AddWorkerResultFrame {
    pub(crate) fn new(worker: WorkerId, worker_title: String, deck_payload: String) -> Self {
        Self {
            worker,
            worker_title,
            deck_payload,
        }
    }

    /// Identity of the pinned worker.
    pub const fn worker(&self) -> &WorkerId {
        &self.worker
    }

    /// Display title of the pinned worker, supplied by the host.
    pub fn worker_title(&self) -> &str {
        &self.worker_title
    }

    /// Deck payload presentation text offered for copying (AW-14), supplied
    /// by the host.
    pub fn deck_payload(&self) -> &str {
        &self.deck_payload
    }
}

/// Add-worker surface projection of `docs/specs/ui/09-add-worker.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddWorkerFrame {
    /// No add-worker surface is shown.
    Closed,
    /// The centered paste dialog is open (AW-3).
    Dialog(AddWorkerDialogFrame),
    /// The result surface of one pinned worker is shown.
    Result(AddWorkerResultFrame),
}
