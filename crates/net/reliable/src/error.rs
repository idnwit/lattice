/// Reliable transport errors. Never carries secret peer bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReliableError {
    /// The peer is unreachable on every path.
    #[error("peer unreachable")]
    Unreachable,
    /// The peer identity did not match the requested node.
    #[error("peer identity mismatch")]
    IdentityMismatch,
    /// The connection or stream is closed.
    #[error("closed")]
    Closed,
    /// The peer refused the connection.
    #[error("refused by peer")]
    Refused,
    /// Socket or endpoint failure.
    #[error("io: {0}")]
    Io(String),
    /// This part of the greenfield skeleton is not implemented yet.
    #[error("unimplemented")]
    Unimplemented,
}

impl ReliableError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unreachable => "reliable.unreachable",
            Self::IdentityMismatch => "reliable.identity_mismatch",
            Self::Closed => "reliable.closed",
            Self::Refused => "reliable.refused",
            Self::Io(_) => "reliable.io",
            Self::Unimplemented => "reliable.unimplemented",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(
            ReliableError::Unimplemented.code(),
            "reliable.unimplemented",
            "case=code"
        );
    }
}
