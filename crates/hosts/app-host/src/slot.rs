//! Internal instance slot and guest transaction outcome state.

use lattice_app_package::{InstanceMode, PackageId};

use crate::directory::InstancePhase;
use crate::package::AppPackage;
use crate::reconcile::ProjectId;
use crate::runner::RunnerDriver;

pub(crate) struct InstanceSlot {
    pub(crate) app_id: String,
    pub(crate) package_id: String,
    /// Package wiring the instance runs; recovery stays on it (PP-21).
    /// `None` for a restored instance whose package was unavailable (IDR-5).
    pub(crate) package: Option<AppPackage>,
    pub(crate) shape: InstanceShape,
    pub(crate) incarnation: u64,
    pub(crate) phase: InstancePhase,
    pub(crate) runner: Option<Box<dyn RunnerDriver>>,
    pub(crate) committed_state: Vec<u8>,
    pub(crate) failure_count: u32,
    /// Whether the package declares spawn templates and receives the process
    /// capability (WR-68).
    pub(crate) process_using: bool,
    /// Manifest-declared read-only query action names (WH-63).
    pub(crate) queries: Vec<String>,
    /// Daemon close mode requested for a closing process-using instance.
    pub(crate) closing_mode: Option<crate::process::PaneCloseMode>,
    /// A committed runner finish awaits its closing transition commits.
    pub(crate) finish_requested: bool,
}

/// Mode, binding, and reconciliation identity of one instance.
#[derive(Clone, Debug)]
pub(crate) struct InstanceShape {
    pub(crate) mode: InstanceMode,
    pub(crate) project: Option<ProjectId>,
    pub(crate) extension_points: Vec<String>,
    /// Canonical create parameters; empty in v1 (ID-30).
    pub(crate) params: String,
    /// Selected package id; `None` for an instance started outside
    /// reconciliation, which the reconciler never touches.
    pub(crate) reconciled: Option<PackageId>,
}

impl InstanceShape {
    /// The shape of `AppHost::start_instance`: an unreconciled worker-mode
    /// instance with no project and no extension points.
    pub(crate) const fn unreconciled_worker() -> Self {
        Self {
            mode: InstanceMode::Worker,
            project: None,
            extension_points: Vec::new(),
            params: String::new(),
            reconciled: None,
        }
    }
}

pub(crate) struct StartedRunner {
    pub(crate) runner: Box<dyn RunnerDriver>,
    pub(crate) state_bytes: Vec<u8>,
}

pub(crate) enum GuestIntentOutcome {
    Success {
        state_bytes: Vec<u8>,
    },
    AppError {
        message: String,
        state_bytes: Vec<u8>,
    },
    Failed {
        charge_guest: bool,
    },
}
