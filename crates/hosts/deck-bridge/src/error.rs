use lattice_input_events::InputEventError;
use lattice_view_tree::ViewTreeError;
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::WasmRuntimeError;
use thiserror::Error;

use crate::outcome::ViewerUnavailable;

/// Failure of bridge construction or render input validation.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum DeckBridgeError {
    /// The application id and instance id cannot form a PM-7 app method.
    #[error("invalid app intent identity: {0}")]
    InvalidIdentity(#[source] WasmRuntimeError),
    /// The supplied render environment violates the WASM runtime contract.
    #[error("invalid render environment: {0}")]
    InvalidRenderEnv(#[source] WasmRuntimeError),
    /// Two accepted trees failed structural reconciliation validation.
    #[error("accepted view tree reconciliation failed: {0}")]
    Reconcile(#[source] ViewTreeError),
}

impl DeckBridgeError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidIdentity(error) | Self::InvalidRenderEnv(error) => error.code(),
            Self::Reconcile(error) => error.code(),
        }
    }
}

/// Failure to deliver one typed input event to the viewer.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum InputError {
    /// The host-supplied event is invalid before canonical encoding.
    #[error("invalid input event: {0}")]
    InvalidEvent(#[source] InputEventError),
    /// No ready viewer exists for the current committed state.
    #[error("viewer unavailable: {0:?}")]
    ViewerUnavailable(ViewerUnavailable),
    /// Viewer `handle` failed after the event was delivered to the port.
    #[error("viewer handle failure: {0}")]
    Viewer(#[source] WasmEngineError),
}

impl InputError {
    /// Stable machine-readable code for input-loss reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidEvent(error) => error.code(),
            Self::ViewerUnavailable(reason) => reason.code(),
            Self::Viewer(error) => error.code(),
        }
    }
}

/// Failure to deliver one 1.1.0 `query-result` to a viewer (WH-68, WH-69).
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum QueryResultError {
    /// No ready viewer exists for the current committed state.
    #[error("viewer unavailable: {0:?}")]
    Unavailable(ViewerUnavailable),
    /// Viewer `query-result` failed after delivery; the viewer follows the
    /// WR-49/WR-70 failure policy.
    #[error("viewer query-result failure: {0}")]
    Viewer(#[source] WasmEngineError),
}

impl QueryResultError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unavailable(reason) => reason.code(),
            Self::Viewer(error) => error.code(),
        }
    }
}
