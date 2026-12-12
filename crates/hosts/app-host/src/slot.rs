//! Internal instance slot and guest transaction outcome state.

use lattice_sync_state::Registry;

use crate::directory::InstancePhase;
use crate::runner::RunnerDriver;

pub(crate) struct InstanceSlot {
    pub(crate) app_id: String,
    pub(crate) package_id: String,
    pub(crate) schema_registry: fn() -> Registry,
    pub(crate) phase: InstancePhase,
    pub(crate) runner: Option<Box<dyn RunnerDriver>>,
    pub(crate) committed_state: Vec<u8>,
    pub(crate) failure_count: u32,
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
