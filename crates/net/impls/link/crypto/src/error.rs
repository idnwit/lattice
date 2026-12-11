/// Noise control-session errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoiseError {
    /// Wire bytes are malformed.
    #[error("malformed noise frame")]
    Malformed,
    /// The initiator identity does not match its Noise static key, or the claimed node is
    /// not a valid connectivity identity (docs/specs/core/01-connectivity.md, CX-44).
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
    /// The session counters are exhausted.
    #[error("counter exhausted")]
    CounterExhausted,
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
            Self::CounterExhausted => "noise.counter_exhausted",
        }
    }
}

impl From<lattice_identity::IdentityError> for NoiseError {
    fn from(_: lattice_identity::IdentityError) -> Self {
        Self::InvalidIdentity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        let cases = [
            (NoiseError::Malformed, "noise.malformed"),
            (NoiseError::InvalidIdentity, "noise.invalid_identity"),
            (NoiseError::HandshakeFailed, "noise.handshake_failed"),
            (NoiseError::DecryptFailed, "noise.decrypt_failed"),
            (NoiseError::Replay, "noise.replay"),
            (NoiseError::CounterExhausted, "noise.counter_exhausted"),
        ];
        for (err, code) in cases {
            assert_eq!(err.code(), code, "case={code}");
        }
    }
}
