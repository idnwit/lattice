use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use crate::app_picker::AppPickerTarget;
use crate::context_actions::{DestructiveTarget, RenameTarget};
use crate::project_create::ProjectCreateFields;
use crate::types::{ShellSurface, WorkerId};
use crate::window::WindowKey;

/// One user input before shell routing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellInput {
    /// Device-local chrome input.
    Chrome(ChromeInput),
    /// Input produced inside an app surface.
    Viewer(ViewerInput),
}

/// Device-local chrome commands owned by the frame, never by apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChromeInput {
    /// Select a worker in the rail.
    SelectWorker(WorkerId),
    /// Focus the instance behind a workspace placement.
    FocusPlacement {
        /// Worker-allocated placement id.
        placement_id: String,
    },
    /// Suppress or restore the focus context of every worker while settings
    /// is active (FU-3, FU-4). Device-local chrome (FR-9).
    SetSettingsActive {
        /// Whether settings is active.
        active: bool,
    },
    /// Dismiss the not-delivered notice of one instance (FB-13).
    DismissNotice {
        /// Instance whose notice is dismissed.
        instance: InstanceId,
    },
    /// Open the add-worker dialog (AW-1, AW-2, FR-30).
    ///
    /// Both entries — the first-run empty-state recovery action and the rail
    /// `+` — produce this one command, because both open the identical
    /// dialog (AW-3). Opening is device-local (FR-9).
    OpenAddWorker,
    /// Close the add-worker dialog. Device-local (FR-9); the host cancels an
    /// attempt that is in flight (AW-12).
    CloseAddWorker,
    /// Submit the pasted payload text of the add-worker dialog.
    ///
    /// The command routes through to the host, which owns validation, the
    /// pin, and the connection; the model never parses the payload.
    SubmitAddWorkerPayload {
        /// Pasted payload text, uninterpreted.
        payload: String,
    },
    /// Open the create-project dialog for the active worker (PS-8, PS-9).
    ///
    /// Both `+ Project` entries — the header action and the PS-7 empty-state
    /// recovery action — produce this one device-local command (FR-9).
    OpenProjectCreate,
    /// Close the create-project dialog. Device-local (FR-9).
    CloseProjectCreate,
    /// Submit the name and folder fields of the create-project dialog (PS-10).
    ///
    /// The command only routes through to the host, which sends
    /// `project.create` to the worker; the model never mutates shared state
    /// optimistically and never validates folders (PS-11, PS-12).
    SubmitProjectCreate(ProjectCreateFields),
    /// Create one session inside a confirmed project of `worker` (PS-13,
    /// PS-14, PS-38).
    ///
    /// The model gates the in-flight state per worker and project; the host
    /// sends `workspace.session.create` without adding an optimistic row
    /// (PS-15, PS-41..PS-48).
    SubmitSessionCreate {
        /// Worker whose project tree owns the project row.
        worker: WorkerId,
        /// Confirmed project id receiving the session.
        project: String,
    },
    /// Select one confirmed session of `worker` as device-local chrome
    /// (PS-16, PS-18, PS-56).
    SelectSession {
        /// Worker whose project tree owns the session row.
        worker: WorkerId,
        /// Confirmed session id.
        session_id: String,
    },
    /// Select one tab of `worker`'s selected session as device-local chrome
    /// (PS-56).
    SelectTab {
        /// Worker whose workspace owns the tab row.
        worker: WorkerId,
        /// Tab id within the selected session.
        tab_id: String,
    },
    /// Move a session or a tab into its own window (WN-1).
    OpenInNewWindow(WindowKey),
    /// Bring the content of a detached window back (WN-8).
    BringBack(WindowKey),
    /// Open the app picker for `target` against the active worker
    /// (AP-14, AP-15, AP-18; WS-6, WS-9).
    OpenAppPicker(AppPickerTarget),
    /// Close the app picker. Device-local; an in-flight creation keeps
    /// running (AP-21).
    CloseAppPicker,
    /// Choose one host-supplied entry of the open picker (AP-5, AP-19).
    SubmitAppPickerEntry {
        /// Application id of the chosen entry.
        app: String,
    },
    /// Open the device-local rename prompt for `target` on the active worker
    /// (PSA-5, WS-56).
    OpenRename(RenameTarget),
    /// Close the device-local rename prompt without sending an RPC (PSA-7).
    CloseRename,
    /// Submit the edited display name or title of the open rename prompt
    /// (PSA-6).
    SubmitRename {
        /// Edited display name or title.
        name: String,
    },
    /// Open the device-local destructive confirmation dialog for `target` on
    /// the active worker (PSA-12, WS-57).
    OpenDestructiveConfirm(DestructiveTarget),
    /// Close the destructive confirmation dialog without rolling back an
    /// already sent call (PSA-14).
    CloseDestructiveConfirm,
    /// Confirm the destructive action of the open confirmation dialog (PSA-13).
    SubmitDestructiveConfirm,
}

/// Viewer input addressed to one projected surface node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewerInput {
    instance: InstanceId,
    surface: ShellSurface,
    key: String,
    event: InputEvent,
    /// `None` addresses the active worker.
    worker: Option<WorkerId>,
}

impl ViewerInput {
    /// Builds a viewer-input candidate.
    pub fn new(
        instance: InstanceId,
        surface: ShellSurface,
        key: impl Into<String>,
        event: InputEvent,
    ) -> Self {
        Self {
            instance,
            surface,
            key: key.into(),
            event,
            worker: None,
        }
    }

    /// Addresses `worker` instead of the active one, because instance ids
    /// repeat across workers (ID-36).
    #[must_use]
    pub fn on_worker(mut self, worker: WorkerId) -> Self {
        self.worker = Some(worker);
        self
    }

    /// The worker the input names, if any.
    #[must_use]
    pub fn worker(&self) -> Option<&WorkerId> {
        self.worker.as_ref()
    }

    /// Target instance.
    pub(crate) fn instance(&self) -> &InstanceId {
        &self.instance
    }

    /// Surface in which the event was produced.
    pub(crate) fn surface(&self) -> ShellSurface {
        self.surface
    }

    /// Target view-node key.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Event payload.
    pub(crate) fn event(&self) -> &InputEvent {
        &self.event
    }
}

/// Result of shell input routing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputRoute {
    /// The input was consumed by device-local chrome.
    Chrome(ChromeInput),
    /// Canonical input-event bytes for one viewer.
    Viewer {
        /// Target instance.
        instance: InstanceId,
        /// Canonical postcard bytes of one `InputEventRecord`.
        bytes: Vec<u8>,
    },
}
