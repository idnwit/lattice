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
    /// A capability section is invalid for the manifest `api` version
    /// (MF-15, MF-26, MF-31).
    #[error("capability section is invalid for this api version")]
    CapabilitySection,
    /// A spawn template violates PR-41 through PR-43.
    #[error("invalid spawn template")]
    InvalidSpawnTemplate,
    /// A spawn template environment entry is malformed, reserved, or
    /// unordered (PR-41, PR-42).
    #[error("invalid spawn template environment")]
    InvalidSpawnEnv,
    /// Spawn templates are not sorted byte-wise by name (MF-24).
    #[error("spawn templates are unsorted")]
    UnsortedSpawnTemplates,
    /// Two spawn templates share one name (MF-24).
    #[error("duplicate spawn template name")]
    DuplicateSpawnTemplate,
    /// A setting schema violates ST-28, ST-31, or ST-32.
    #[error("invalid setting schema")]
    InvalidSettingSchema,
    /// A setting schema default violates ST-12.
    #[error("invalid setting default")]
    InvalidSettingDefault,
    /// Apps may not declare a `worker` scope setting (ST-33, ST-25).
    #[error("app may not declare a worker-scope setting")]
    SettingScopeNotAllowed,
    /// Settings declarations are not sorted byte-wise by name (MF-25).
    #[error("settings are unsorted")]
    UnsortedSettings,
    /// Two settings declarations share one name (MF-25).
    #[error("duplicate setting name")]
    DuplicateSetting,
    /// A resolved `SettingsSnapshot` exceeds `MAX_SETTINGS_SNAPSHOT_BYTES`
    /// (ST-37).
    #[error("settings snapshot exceeds MAX_SETTINGS_SNAPSHOT_BYTES")]
    SettingsSnapshotTooLarge,
    /// A manifest query action name is malformed or over bound (MF-30).
    #[error("invalid query action name")]
    InvalidQuery,
    /// Manifest queries are not sorted byte-wise (MF-30).
    #[error("manifest queries are unsorted")]
    UnsortedQueries,
    /// Two manifest queries name one action (MF-30).
    #[error("duplicate manifest query")]
    DuplicateQuery,
    /// A capability declaration names an unknown capability or has no
    /// resources (MF-33).
    #[error("invalid capability declaration")]
    InvalidCapability,
    /// A resource declaration violates MF-34.
    #[error("invalid capability resource")]
    InvalidResource,
    /// Capability declarations are not sorted byte-wise by name (MF-35).
    #[error("capabilities are unsorted")]
    UnsortedCapabilities,
    /// Two capability declarations share one name (MF-35).
    #[error("duplicate capability")]
    DuplicateCapability,
    /// Resources of one capability are not sorted byte-wise (MF-35).
    #[error("capability resources are unsorted")]
    UnsortedResources,
    /// Two resources of one capability are equal (MF-35).
    #[error("duplicate capability resource")]
    DuplicateResource,
    /// A manifest field is invalid for the declared `api` version (MF-66).
    #[error("invalid manifest for this api version")]
    InvalidManifest,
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
            Self::CapabilitySection => "package.capability_section",
            Self::InvalidSpawnTemplate => "package.invalid_spawn_template",
            Self::InvalidSpawnEnv => "package.invalid_spawn_env",
            Self::UnsortedSpawnTemplates => "package.unsorted_spawn_templates",
            Self::DuplicateSpawnTemplate => "package.duplicate_spawn_template",
            Self::InvalidSettingSchema => "package.invalid_setting_schema",
            Self::InvalidSettingDefault => "package.invalid_setting_default",
            Self::SettingScopeNotAllowed => "package.setting_scope_not_allowed",
            Self::UnsortedSettings => "package.unsorted_settings",
            Self::DuplicateSetting => "package.duplicate_setting",
            Self::SettingsSnapshotTooLarge => "package.settings_snapshot_too_large",
            Self::InvalidQuery => "package.invalid_query",
            Self::UnsortedQueries => "package.unsorted_queries",
            Self::DuplicateQuery => "package.duplicate_query",
            Self::InvalidCapability => "package.invalid_capability",
            Self::InvalidResource => "package.invalid_resource",
            Self::UnsortedCapabilities => "package.unsorted_capabilities",
            Self::DuplicateCapability => "package.duplicate_capability",
            Self::UnsortedResources => "package.unsorted_resources",
            Self::DuplicateResource => "package.duplicate_resource",
            Self::InvalidManifest => "package.invalid_manifest",
        }
    }
}
