use lattice_sync_replica::ResumePoint;
use lattice_view_tree::{DiffPlan, ViewTreeError};
use lattice_wasm_engine::WasmEngineError;

/// Result of checking or loading the replica's committed state position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateRefresh {
    /// The replica has no confirmed incarnation state to load.
    NoCommittedState,
    /// The position is already the last successfully loaded position.
    Unchanged {
        /// Current committed resume position.
        position: ResumePoint,
    },
    /// The identical position already failed to load and is not retried.
    LoadRetrySuppressed {
        /// Committed position whose load failure is preserved.
        position: ResumePoint,
    },
    /// The current committed state was loaded into a live viewer.
    Loaded {
        /// Loaded committed resume position.
        position: ResumePoint,
    },
    /// Viewer `load` failed for this position.
    LoadFailed {
        /// Committed position whose load failed.
        position: ResumePoint,
        /// Invocation failure returned by the viewer port.
        error: WasmEngineError,
    },
    /// A fresh viewer could not be instantiated for this position.
    InstantiationFailed {
        /// Committed position that required a viewer.
        position: ResumePoint,
        /// Instantiation failure returned by the viewer factory.
        error: WasmEngineError,
    },
    /// The cumulative viewer trap budget is exhausted.
    TrapBudgetExhausted {
        /// Committed position that required a viewer.
        position: ResumePoint,
    },
}

/// Why no viewer tree is available for rendering or input delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewerUnavailable {
    /// No validated committed state exists yet.
    NoCommittedState,
    /// The current state load failed.
    LoadFailed(WasmEngineError),
    /// The same failed state position is not retried automatically.
    LoadRetrySuppressed,
    /// Viewer instantiation failed.
    InstantiationFailed(WasmEngineError),
    /// A prior viewer failure makes the logical viewer unavailable.
    ViewerNotReady,
    /// The cumulative trap budget stopped viewer recreation.
    TrapBudgetExhausted,
}

impl ViewerUnavailable {
    /// Stable machine-readable code for logs and input-loss reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoCommittedState => "deck_bridge.no_committed_state",
            Self::LoadFailed(error) | Self::InstantiationFailed(error) => error.code(),
            Self::LoadRetrySuppressed => "deck_bridge.load_retry_suppressed",
            Self::ViewerNotReady => "deck_bridge.viewer_not_ready",
            Self::TrapBudgetExhausted => "deck_bridge.viewer_trap_budget_exhausted",
        }
    }
}

/// Closed result of one viewer render and reconciliation step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderOutcome {
    /// A canonical valid tree was accepted and diffed against the baseline.
    Accepted {
        /// Ordered reconciliation operations against the prior baseline.
        diff: DiffPlan,
    },
    /// The tree was malformed; it is discarded and the baseline is unchanged.
    Malformed {
        /// Canonical decode or structural validation failure.
        error: ViewTreeError,
    },
    /// The tree vocabulary is not accepted; render the non-interactive
    /// outside-the-tree placeholder. The reconciliation baseline was cleared.
    Incompatible {
        /// Version declared by the canonical tree prefix.
        vocabulary_version: u32,
    },
    /// No viewer render could run; render a host-owned unavailable placeholder.
    Unavailable {
        /// Stable unavailability reason.
        reason: ViewerUnavailable,
    },
    /// Viewer `render` itself failed; render the failed-surface placeholder.
    RenderFailed {
        /// Invocation failure returned by the viewer port.
        error: WasmEngineError,
    },
}

/// One app intent produced by viewer input handling.
///
/// The method and payload are immutable after construction. The method is the
/// full PM-7 wire method and the payload is the exact opaque action payload
/// returned by the viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIntent {
    method: String,
    payload: Vec<u8>,
}

impl AppIntent {
    pub(crate) fn new(method: String, payload: Vec<u8>) -> Self {
        Self { method, payload }
    }

    /// Full wire method `app.<app-id>.<iid>.<action>`.
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Raw app-owned payload bytes, copied exactly from the viewer action.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// One pending read-only app query surfaced by a 1.1.0 viewer (WH-67).
///
/// The method is the final `<action>` segment only; the caller adds the
/// application id and instance id when forming the wire method (WR-45).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppQuery {
    method: String,
    payload: Vec<u8>,
}

impl AppQuery {
    pub(crate) fn new(method: String, payload: Vec<u8>) -> Self {
        Self { method, payload }
    }

    /// Final `<action>` segment of the query request.
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Raw app-owned request payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}
