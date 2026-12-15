use thiserror::Error;

/// Terminal app error whose display text is the exact wire error code.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TermError {
    /// Action after shell exit or a failed process call.
    #[error("no_shell")]
    NoShell,
    /// Grid size zero or above the grid bound.
    #[error("bad_size")]
    BadSize,
    /// Stale scrollback epoch.
    #[error("bad_epoch")]
    BadEpoch,
    /// Malformed or unsupported request.
    #[error("bad_request")]
    BadRequest,
    /// Committed state bytes are malformed or invalid.
    #[error("invalid_state")]
    InvalidState,
}
