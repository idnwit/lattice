use lattice_app_package::PackageError;
use thiserror::Error;

/// Failure of the package build step.
///
/// Variants never carry manifest text or module bytes. Stable
/// machine-readable codes are available through [`BuildError::code`].
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum BuildError {
    /// The manifest text is not valid TOML.
    #[error("manifest is not valid TOML")]
    Syntax,
    /// A key or section outside the MF field table is present (MF-1).
    #[error("manifest holds a key outside the v1 field set")]
    UnknownField,
    /// A capability section invalid in v1 is present (MF-15).
    #[error("manifest holds a capability section invalid in v1")]
    CapabilitySection,
    /// A required field is missing or a field has the wrong type or value
    /// spelling (MF-12).
    #[error("manifest field is missing or mistyped")]
    InvalidField,
    /// The converted manifest or package fails a package contract check.
    #[error(transparent)]
    Package(#[from] PackageError),
}

impl BuildError {
    /// Stable machine-readable code of this failure.
    ///
    /// [`BuildError::Package`] keeps the code of its [`PackageError`].
    pub const fn code(self) -> &'static str {
        match self {
            Self::Syntax => "package_build.syntax",
            Self::UnknownField => "package_build.unknown_field",
            Self::CapabilitySection => "package_build.capability_section",
            Self::InvalidField => "package_build.invalid_field",
            Self::Package(error) => error.code(),
        }
    }
}
