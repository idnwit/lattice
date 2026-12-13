use thiserror::Error;

/// Failure of package decoding, verification, or validation.
///
/// Variants never carry package bytes or peer payloads. Stable
/// machine-readable codes are available through [`PackageError::code`].
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum PackageError {
    /// Canonical package bytes exceed `MAX_PACKAGE_BYTES` (PKR-15).
    #[error("package exceeds MAX_PACKAGE_BYTES")]
    TooLarge,
    /// Bytes do not decode as the package record; trailing bytes are
    /// [`PackageError::NonCanonical`] instead.
    #[error("package bytes are malformed")]
    Malformed,
    /// Bytes decode but their re-encoding differs (PP-37, MF-8).
    #[error("package bytes are not canonical")]
    NonCanonical,
    /// Bytes hash to another package identifier (PP-14, PKR-11).
    #[error("package bytes do not match the package identifier")]
    HashMismatch,
    /// Text is not a 64-character lowercase hex package identifier (PP-33).
    #[error("invalid package identifier")]
    InvalidPackageId,
    /// `id` breaks the PM-7 application-id grammar or its byte bound
    /// (MF-3, MF-7).
    #[error("invalid application id")]
    InvalidAppId,
    /// `version` is not a canonical semantic version string (MF-4).
    #[error("invalid application version")]
    InvalidVersion,
    /// `api` is not `lattice:app@<semantic version>` (MF-5).
    #[error("invalid api")]
    InvalidApi,
    /// `api` names a pre-release (MF-20) or a version outside the accepted
    /// range (WR-4).
    #[error("unsupported api version")]
    UnsupportedApi,
    /// A `project` or `worker` mode declares `runner` `none` (IM-4).
    #[error("scoped instance mode requires a runner")]
    ScopedModeWithoutRunner,
    /// Runner module presence mismatches `runner` (MF-6).
    #[error("runner module presence mismatches the manifest")]
    RunnerMismatch,
    /// An extension entry names an unknown point (EX-19).
    #[error("unknown extension point")]
    UnknownExtensionPoint,
    /// `extensions` is not sorted by `point` (MF-14).
    #[error("extensions are unsorted")]
    UnsortedExtensions,
    /// Two extension entries name one point (EX-23).
    #[error("duplicate extension point")]
    DuplicateExtension,
    /// `runner` `none` with an extension entry (EX-26).
    #[error("viewer-only package declares extensions")]
    ExtensionsWithoutRunner,
}

impl PackageError {
    /// Stable machine-readable code of this failure.
    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "package.too_large",
            Self::Malformed => "package.malformed",
            Self::NonCanonical => "package.non_canonical",
            Self::HashMismatch => "package.hash_mismatch",
            Self::InvalidPackageId => "package.invalid_id",
            Self::InvalidAppId => "package.invalid_app_id",
            Self::InvalidVersion => "package.invalid_version",
            Self::InvalidApi => "package.invalid_api",
            Self::UnsupportedApi => "package.unsupported_api",
            Self::ScopedModeWithoutRunner => "package.scoped_mode_without_runner",
            Self::RunnerMismatch => "package.runner_mismatch",
            Self::UnknownExtensionPoint => "package.unknown_extension_point",
            Self::UnsortedExtensions => "package.unsorted_extensions",
            Self::DuplicateExtension => "package.duplicate_extension",
            Self::ExtensionsWithoutRunner => "package.extensions_without_runner",
        }
    }
}
