use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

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
