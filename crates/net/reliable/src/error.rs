/// Reliable transport errors. Never carries secret peer bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReliableError {
    /// The peer is unreachable on every path.
    #[error("peer unreachable")]
    Unreachable,
    /// Handshake authentication failed: wrong key or unpinned peer.
    #[error("authentication failed")]
    Auth,
    /// The connection or stream is closed.
    #[error("closed")]
    Closed,
    /// The peer refused the connection.
    #[error("refused by peer")]
    Refused,
    /// Socket or endpoint failure.
    #[error("io: {0}")]
    Io(String),
}

impl ReliableError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unreachable => "reliable.unreachable",
            Self::Auth => "reliable.auth",
            Self::Closed => "reliable.closed",
            Self::Refused => "reliable.refused",
            Self::Io(_) => "reliable.io",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(ReliableError::Auth.code(), "reliable.auth", "case=auth");
        assert_eq!(
            ReliableError::Closed.code(),
            "reliable.closed",
            "case=closed"
        );
    }
}
