//! Device-local app-picker projection of `docs/specs/ui/08-app-picker.md`.
//!
//! The model stores only device-local presentation facts: the open picker's
//! target worker and placement target, the host-supplied entries, one opaque
//! host-supplied error code, and per-worker pending state. Choosing an entry
//! never mutates shared workspace state optimistically and never emits copy.

use std::collections::BTreeMap;

use crate::types::WorkerId;
use crate::window::WindowKey;

/// Stable code of AP-26 for a picker submission on an unusable link.
pub(crate) const APP_OFFLINE_CODE: &str = "app.offline";
/// Stable code for a new-tab target absent from confirmed `/workspace`.
pub(crate) const APP_NO_SESSION_CODE: &str = "app.no_session";
/// Stable code for an existing-tab target absent from confirmed `/workspace`.
pub(crate) const APP_NO_TAB_CODE: &str = "app.no_tab";

/// One host-supplied picker entry (AP-1..AP-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPickerEntry {
    app: String,
    name: String,
}

impl AppPickerEntry {
    /// Builds one picker entry from an application id and display name.
    pub fn new(app: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            app: app.into(),
            name: name.into(),
        }
    }

    /// Application id the choice creates (IR-4).
    pub fn app(&self) -> &str {
        &self.app
    }

    /// Display name of the entry.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Placement target of one picker creation (WS-6, WS-9, AP-12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPickerTarget {
    kind: AppPickerTargetKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppPickerTargetKind {
    NewTab { session: String },
    ExistingTab { tab: String },
}

impl AppPickerTarget {
    /// Targets a new tab in confirmed session `session` (WS-6, AP-14, AP-32).
    pub fn new_tab(session: impl Into<String>) -> Self {
        Self {
            kind: AppPickerTargetKind::NewTab {
                session: session.into(),
            },
        }
    }

    /// Targets confirmed tab `tab` (WS-9, AP-15).
    pub fn existing_tab(tab: impl Into<String>) -> Self {
        Self {
            kind: AppPickerTargetKind::ExistingTab { tab: tab.into() },
        }
    }

    /// Target session id of a new-tab target, if any.
    pub fn session(&self) -> Option<&str> {
        match &self.kind {
            AppPickerTargetKind::NewTab { session } => Some(session),
            AppPickerTargetKind::ExistingTab { .. } => None,
        }
    }

    /// Target tab id of an existing-tab target, if any.
    pub fn tab(&self) -> Option<&str> {
        match &self.kind {
            AppPickerTargetKind::NewTab { .. } => None,
            AppPickerTargetKind::ExistingTab { tab } => Some(tab),
        }
    }

    /// Stable error code when this target is absent from confirmed state.
    pub(crate) fn missing_code(&self) -> &'static str {
        match &self.kind {
            AppPickerTargetKind::NewTab { .. } => APP_NO_SESSION_CODE,
            AppPickerTargetKind::ExistingTab { .. } => APP_NO_TAB_CODE,
        }
    }
}

/// Device-local picker dialog projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPickerDialogFrame {
    worker: WorkerId,
    target: AppPickerTarget,
    entries: Vec<AppPickerEntry>,
    pending: bool,
    error: Option<&'static str>,
}

impl AppPickerDialogFrame {
    pub(crate) fn new(
        worker: WorkerId,
        target: AppPickerTarget,
        entries: Vec<AppPickerEntry>,
        pending: bool,
        error: Option<&'static str>,
    ) -> Self {
        Self {
            worker,
            target,
            entries,
            pending,
            error,
        }
    }

    /// Worker whose workspace the target belongs to (AP-17).
    pub const fn worker(&self) -> &WorkerId {
        &self.worker
    }

    /// Placement target of the chosen entry (AP-12, AP-14, AP-15).
    pub const fn target(&self) -> &AppPickerTarget {
        &self.target
    }

    /// Host-supplied pane-mode entries (AP-1..AP-3).
    pub fn entries(&self) -> &[AppPickerEntry] {
        &self.entries
    }

    /// Whether a creation for this dialog's worker is in flight (AP-25).
    pub const fn pending(&self) -> bool {
        self.pending
    }

    /// Host-supplied stable error code of the last failure, if any (AP-9, AP-27).
    pub const fn error(&self) -> Option<&'static str> {
        self.error
    }
}

/// App-picker surface projection of `docs/specs/ui/08-app-picker.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppPickerFrame {
    /// No picker dialog is shown.
    Closed,
    /// The centered picker dialog is open.
    Open(AppPickerDialogFrame),
}

/// Device-local app-picker dialog state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum AppPickerState {
    /// No dialog.
    #[default]
    Closed,
    /// Dialog open for one worker and target, optionally carrying one opaque
    /// stable error code of the last submission.
    Open {
        /// Worker whose workspace owns the target.
        worker: WorkerId,
        /// Placement target of the chosen entry.
        target: AppPickerTarget,
        /// Opaque stable error code.
        error: Option<&'static str>,
    },
}

impl AppPickerState {
    /// Projects the state with the per-worker pending set and entries.
    pub(crate) fn frame(
        &self,
        pending: &BTreeMap<WorkerId, WindowKey>,
        entries: &[AppPickerEntry],
    ) -> AppPickerFrame {
        match self {
            Self::Closed => AppPickerFrame::Closed,
            Self::Open {
                worker,
                target,
                error,
            } => AppPickerFrame::Open(AppPickerDialogFrame::new(
                worker.clone(),
                target.clone(),
                entries.to_vec(),
                pending.contains_key(worker),
                *error,
            )),
        }
    }
}
