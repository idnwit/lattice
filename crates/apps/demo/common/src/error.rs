use thiserror::Error;

/// Application-level validation failure returned as a guest error string.
///
/// Every display string is fixed, ASCII, and far below the v1 ABI
/// `MAX_ERROR_BYTES` bound.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum DemoError {
    /// Schema/ABI v1 `init` received nonzero parameter bytes.
    #[error("demo init params must be empty")]
    NonEmptyInitParams,
    /// Committed state bytes are malformed, non-canonical, or out of schema.
    #[error("invalid demo state")]
    InvalidState,
    /// The final action segment is not one of the four demo methods.
    #[error("unknown demo method")]
    UnknownMethod,
    /// The method payload does not match its exact schema.
    #[error("invalid demo intent payload")]
    InvalidPayload,
    /// A submitted or stored note exceeds `DEMO_MAX_NOTE_BYTES`.
    #[error("demo note is too large")]
    NoteTooLarge,
    /// Viewer `handle` received malformed or non-canonical input-event bytes.
    #[error("invalid input event")]
    InvalidInputEvent,
}
