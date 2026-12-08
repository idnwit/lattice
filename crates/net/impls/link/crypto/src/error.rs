/// Noise control-session errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoiseError {
    /// Wire bytes are malformed.
    #[error("malformed noise frame")]
    Malformed,
    /// The initiator identity does not match its Noise static key.
    #[error("invalid identity")]
    InvalidIdentity,
    /// Noise handshake failed.
    #[error("handshake failed")]
    HandshakeFailed,
    /// Control record decryption failed.
    #[error("decrypt failed")]
    DecryptFailed,
    /// The counter is replayed or outside the replay window.
    #[error("replayed counter")]
    Replay,
    /// The destination session is unknown.
    #[error("unknown session")]
    UnknownSession,
    /// The session counters are exhausted.
    #[error("counter exhausted")]
    CounterExhausted,
    /// This greenfield boundary is not implemented yet.
    #[error("unimplemented")]
    Unimplemented,
}

impl NoiseError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Malformed => "noise.malformed",
            Self::InvalidIdentity => "noise.invalid_identity",
            Self::HandshakeFailed => "noise.handshake_failed",
            Self::DecryptFailed => "noise.decrypt_failed",
            Self::Replay => "noise.replay",
            Self::UnknownSession => "noise.unknown_session",
            Self::CounterExhausted => "noise.counter_exhausted",
            Self::Unimplemented => "noise.unimplemented",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(NoiseError::Malformed.code(), "noise.malformed", "case=code");
        assert_eq!(
            NoiseError::Unimplemented.code(),
            "noise.unimplemented",
            "case=unimplemented"
        );
    }
}
