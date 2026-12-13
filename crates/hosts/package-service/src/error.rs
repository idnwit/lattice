//! Failures of one outgoing `pkg` call.

use lattice_app_package::{PackageError, PkgCodecError, PkgError};
use lattice_rpc::RpcError;
use thiserror::Error;

/// Why one outgoing `pkg.inventory` or `pkg.get` call produced no usable
/// answer.
///
/// Variants never carry package bytes.
#[derive(Debug, Error)]
pub enum FetchError {
    /// The call failed below the method layer: transport, reset, or framing.
    #[error("pkg call failed: {0}")]
    Rpc(#[from] RpcError),
    /// The response is not canonical postcard of the method response.
    #[error(transparent)]
    Decode(#[from] PkgCodecError),
    /// The callee answered with a [`PkgError`].
    #[error("pkg call rejected: {0:?}")]
    Rejected(PkgError),
    /// The returned bytes fail PP-14 or PP-37 (PKR-12).
    #[error(transparent)]
    Invalid(#[from] PackageError),
    /// No response arrived within `PKG_FETCH_DEADLINE` (PKR-17).
    #[error("pkg fetch deadline passed")]
    Deadline,
    /// The fetch task was dropped before it finished.
    #[error("pkg fetch abandoned")]
    Abandoned,
}

impl FetchError {
    /// Stable machine-readable code of this failure.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Rpc(error) => error.code(),
            Self::Decode(error) => error.code(),
            Self::Rejected(PkgError::UnknownPackage) => "pkg.unknown_package",
            Self::Rejected(PkgError::InvalidRequest) => "pkg.invalid_request",
            Self::Rejected(PkgError::CacheFull) => "pkg.cache_full",
            Self::Invalid(error) => error.code(),
            Self::Deadline => "pkg.fetch_deadline",
            Self::Abandoned => "pkg.fetch_abandoned",
        }
    }
}
