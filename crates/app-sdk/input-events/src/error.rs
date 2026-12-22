use thiserror::Error;

/// Validation or canonical-encoding failure of one input event.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum InputEventError {
    /// Bytes are malformed, trailing, or non-canonical postcard.
    #[error("encoding is not canonical postcard")]
    Decode,
    /// The target key is empty.
    #[error("target key is empty")]
    EmptyKey,
    /// A size bound is violated.
    #[error("bound violated: {what}")]
    Bound {
        /// Stable machine-readable bound name.
        what: &'static str,
    },
    /// A `character` payload is not exactly one Unicode scalar value.
    #[error("character payload is not exactly one Unicode scalar value")]
    InvalidCharacter,
    /// A resize column or row count is zero.
    #[error("resize dimension is zero")]
    ZeroResizeDimension,
    /// A mouse action and button pair is invalid.
    #[error("mouse action and button pair is invalid")]
    InvalidMousePair,
    /// A multi press counts neither two nor three clicks.
    #[error("multi press count is neither 2 nor 3")]
    InvalidClickCount,
}

impl InputEventError {
    /// Stable machine-readable code for logs and input-loss reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode => "input_event.decode",
            Self::EmptyKey => "input_event.empty_key",
            Self::Bound { .. } => "input_event.bound",
            Self::InvalidCharacter => "input_event.invalid_character",
            Self::ZeroResizeDimension => "input_event.zero_resize_dimension",
            Self::InvalidMousePair => "input_event.invalid_mouse_pair",
            Self::InvalidClickCount => "input_event.invalid_click_count",
        }
    }
}
