use lattice_terminal_grid::GridError;
use thiserror::Error;

/// Failure of one terminal emulator operation.
///
/// Wire-facing variants carry the stable `TermError` codes of the terminal
/// shell action contract; [`EmulatorError::Grid`] reports a domain snapshot or
/// patch failure and delegates to [`GridError::code`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum EmulatorError {
    /// Grid dimensions are zero or above `MAX_GRID_COLS` / `MAX_GRID_ROWS`.
    #[error("invalid grid size")]
    BadSize,
    /// A scrollback query epoch differs from the current scrollback epoch.
    #[error("stale scrollback epoch")]
    BadEpoch,
    /// A request, key character payload, paste bound, or mouse pair is invalid.
    #[error("invalid request")]
    BadRequest,
    /// A canonical `GridScreen` snapshot, row, or patch failed validation.
    #[error(transparent)]
    Grid(GridError),
}

impl EmulatorError {
    /// Stable machine-readable error code for logs and intent results.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadSize => "bad_size",
            Self::BadEpoch => "bad_epoch",
            Self::BadRequest => "bad_request",
            Self::Grid(error) => error.code(),
        }
    }
}

impl From<GridError> for EmulatorError {
    fn from(error: GridError) -> Self {
        Self::Grid(error)
    }
}
