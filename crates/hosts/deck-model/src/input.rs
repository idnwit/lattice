use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use crate::project_create::ProjectCreateFields;
use crate::types::{ShellSurface, WorkerId};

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
    /// Dismiss the not-delivered notice of one instance (FB-13).
    DismissNotice {
        /// Instance whose notice is dismissed.
        instance: InstanceId,
    },
    /// Open the add-worker paste dialog (AW-1, AW-2, FR-30).
    ///
    /// Both entries — the first-run empty-state recovery action and the rail
    /// `+` — produce this one command, because both open the identical
    /// dialog (AW-3). Opening is device-local (FR-9).
    OpenAddWorker,
    /// Close the add-worker surface, dialog or result. Device-local (FR-9).
    CloseAddWorker,
    /// Submit the pasted payload text of the add-worker dialog.
    ///
    /// The command only routes through to the host, which owns validation,
    /// the atomic pin write, and live application; the model never parses
    /// the payload and never mutates on submission.
    SubmitAddWorkerPayload {
        /// Pasted payload text, uninterpreted.
        payload: String,
    },
    /// Copy the deck payload presented on the add-worker result surface
    /// (AW-14). Routes through to the host, which owns the clipboard.
    CopyAddWorkerDeckPayload,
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
}

/// Viewer input addressed to one projected surface node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewerInput {
    instance: InstanceId,
    surface: ShellSurface,
    key: String,
    event: InputEvent,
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
        }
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
