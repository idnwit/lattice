use thiserror::Error;

/// Wire decode failure of the sync channel envelope.
///
/// One variant by design: every violation — malformed, trailing,
/// non-canonical, unknown variant — has the same protocol reaction, a
/// channel reset as incompatible peer. The error never carries peer bytes.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum SyncWireError {
    /// Bytes are not the canonical postcard encoding of a [`crate::SyncMessage`].
    #[error("not the canonical postcard encoding of a sync message")]
    Decode,
}

impl SyncWireError {
    /// Stable machine-readable code for logs and cross-crate reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode => "sync_wire.decode",
        }
    }
}
