use thiserror::Error;

/// Errors returned by [`crate::RunnerLogic`], [`crate::ViewerLogic`], and state codecs.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FilesError {
    /// Non-empty `init` parameters were passed.
    #[error("files init requires empty params")]
    NonEmptyInitParams,
    /// Committed state bytes are malformed or violate the files schema.
    #[error("invalid files state")]
    InvalidState,
    /// Unknown intent method name.
    #[error("unknown files intent method")]
    UnknownMethod,
    /// Malformed or unexpected intent payload.
    #[error("invalid files intent payload")]
    InvalidPayload,
    /// Path violates project relative path rules.
    #[error("invalid relative path")]
    InvalidPath,
    /// Input event bytes failed decoding under `lattice-input-events`.
    #[error("invalid input event")]
    InvalidInputEvent,
    /// Expanded directory cap was reached.
    #[error("expanded directory limit exceeded")]
    TooManyExpanded,
    /// Directory listing exceeded entry limit.
    #[error("directory entry limit exceeded")]
    TooManyEntries,
    /// Encoded state payload exceeded owner size bound.
    #[error("files state exceeds payload bound")]
    StateTooLarge,
}
