//! The validated v1 manifest of `docs/specs/app_sdk/12-package-manifest.md`.

use std::cmp::Ordering;

use lattice_wasm_runtime::{
    FIRST_REJECTED_WIT_VERSION, MIN_ACCEPTED_WIT_VERSION, PackageVersion, is_valid_app_id,
};
use lattice_workspace::IDIR_MAX_APP_BYTES;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::capabilities::{
    CapabilityDecl, validate_capability_order, validate_capability_rules_for_api,
};
use crate::error::PackageError;
use crate::queries::validate_queries;
use crate::settings::{SettingDecl, validate_setting_order, validate_setting_rules};
use crate::spawn::{SpawnTemplate, validate_spawn_order, validate_spawn_rules};

/// Prefix of the `api` field: the WIT package id of WR-1 and `@` (MF-5).
const API_PREFIX: &str = "lattice:app@";

/// Known v1 extension points of the shape table of
/// `docs/specs/app_sdk/09-extensions.md`, sorted byte-wise (EX-19).
pub const EXTENSION_POINTS: [&str; 4] = ["statusbar", "tools", "tray", "workerpanel"];

/// Instance mode of IM-1; variant order is the MF-9 encoding
/// `0 = pane`, `1 = project`, `2 = worker`.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum InstanceMode {
    /// Explicitly created instances (IM-6).
    Pane,
    /// One singleton per project (IM-28).
    Project,
    /// One singleton per worker (IM-33).
    Worker,
}

impl InstanceMode {
    /// The manifest and instance-directory spelling of this mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pane => "pane",
            Self::Project => "project",
            Self::Worker => "worker",
        }
    }

    /// Whether this is a scoped mode, `project` or `worker`.
    const fn is_scoped(self) -> bool {
        !matches!(self, Self::Pane)
    }
}

/// Runner presence of MF-6; variant order is the MF-10 encoding
/// `0 = wasm`, `1 = none`.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Runner {
    /// The package carries a `runner.wasm` module.
    Wasm,
    /// The package is viewer-only.
    None,
}

/// A validated v1 manifest (MF-1 through MF-14).
///
/// Every value passed every manifest check of the MF validation table that
/// one manifest can decide alone. The package-level runner module check
/// (MF-6) belongs to [`crate::Package`], and the cross-package mode check
/// (PP-6) belongs to the worker cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    id: String,
    version: Version,
    api: Version,
    instance_mode: InstanceMode,
    runner: Runner,
    extensions: Vec<String>,
    spawn: Vec<SpawnTemplate>,
    settings: Vec<SettingDecl>,
    queries: Vec<String>,
    capabilities: Vec<CapabilityDecl>,
}

impl Manifest {
    /// Validates the canonical manifest fields in MF field-table order.
    ///
    /// `extensions` are the `point` values of the `[[extensions]]` entries
    /// and must already be sorted (MF-14); the build step sorts them.
    ///
    /// # Errors
    ///
    /// The [`PackageError`] of the first failed check, in the order of the
    /// MF validation table (MF-19).
    pub fn try_new(
        id: String,
        version: &str,
        api: &str,
        instance_mode: InstanceMode,
        runner: Runner,
        extensions: Vec<String>,
    ) -> Result<Self, PackageError> {
        Self::try_new_with_capabilities(
            id,
            version,
            api,
            instance_mode,
            runner,
            extensions,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    /// Validates a manifest including 1.1.0 capability declarations.
    ///
    /// `spawn`, `settings`, and `queries` must already be sorted and unique;
    /// the build step sorts them (MF-28).
    ///
    /// # Errors
    ///
    /// The [`PackageError`] of the first failed check, in the order of the
    /// MF validation table (MF-19).
    #[expect(
        clippy::too_many_arguments,
        reason = "the canonical manifest record has nine fields in MF-8 layout order"
    )]
    pub fn try_new_with_capabilities(
        id: String,
        version: &str,
        api: &str,
        instance_mode: InstanceMode,
        runner: Runner,
        extensions: Vec<String>,
        spawn: Vec<SpawnTemplate>,
        settings: Vec<SettingDecl>,
        queries: Vec<String>,
    ) -> Result<Self, PackageError> {
        Self::try_new_with_capabilities_checked(
            id,
            version,
            api,
            instance_mode,
            runner,
            extensions,
            spawn,
            settings,
            queries,
            Vec::new(),
            |_| Ok(()),
        )
    }

    /// Full validated manifest constructor with the internal MF-6 hook.
    #[expect(
        clippy::too_many_arguments,
        reason = "the canonical manifest record has nine fields in MF-8 layout order"
    )]
    pub(crate) fn try_new_with_capabilities_checked(
        id: String,
        version: &str,
        api: &str,
        instance_mode: InstanceMode,
        runner: Runner,
        extensions: Vec<String>,
        spawn: Vec<SpawnTemplate>,
        settings: Vec<SettingDecl>,
        queries: Vec<String>,
        capabilities: Vec<CapabilityDecl>,
        runner_module: impl FnOnce(Runner) -> Result<(), PackageError>,
    ) -> Result<Self, PackageError> {
        if !is_valid_app_id(&id) || id.len() > IDIR_MAX_APP_BYTES {
            return Err(PackageError::InvalidAppId);
        }
        let version = parse_canonical_semver(version).ok_or(PackageError::InvalidVersion)?;
        let api = parse_api(api)?;
        if !api_version_supports_capabilities(&api)
            && (!spawn.is_empty() || !settings.is_empty() || !queries.is_empty())
        {
            return Err(PackageError::CapabilitySection);
        }
        if !api_version_supports_declarations(&api) && !capabilities.is_empty() {
            return Err(PackageError::CapabilitySection);
        }
        if instance_mode.is_scoped() && runner == Runner::None {
            return Err(PackageError::ScopedModeWithoutRunner);
        }
        runner_module(runner)?;
        validate_extensions(&extensions, runner)?;
        validate_spawn_rules(&spawn)?;
        validate_setting_rules(&settings)?;
        validate_spawn_order(&spawn)?;
        validate_setting_order(&settings)?;
        validate_queries(&queries)?;
        validate_capability_rules_for_api(api.major, api.minor, &capabilities)?;
        validate_capability_order(&capabilities)?;
        Ok(Self {
            id,
            version,
            api,
            instance_mode,
            runner,
            extensions,
            spawn,
            settings,
            queries,
            capabilities,
        })
    }

    /// Validates a manifest including 1.2.0 capability declarations.
    ///
    /// `spawn`, `settings`, `queries`, and `capabilities` must already be
    /// sorted and unique; the build step sorts them (MF-28, MF-35).
    ///
    /// # Errors
    ///
    /// The [`PackageError`] of the first failed check, in the order of the
    /// MF validation table (MF-19).
    #[expect(
        clippy::too_many_arguments,
        reason = "the canonical 1.2.0 manifest record has ten fields in MF-8 layout order"
    )]
    pub fn try_new_with_declarations(
        id: String,
        version: &str,
        api: &str,
        instance_mode: InstanceMode,
        runner: Runner,
        extensions: Vec<String>,
        spawn: Vec<SpawnTemplate>,
        settings: Vec<SettingDecl>,
        queries: Vec<String>,
        capabilities: Vec<CapabilityDecl>,
    ) -> Result<Self, PackageError> {
        Self::try_new_with_capabilities_checked(
            id,
            version,
            api,
            instance_mode,
            runner,
            extensions,
            spawn,
            settings,
            queries,
            capabilities,
            |_| Ok(()),
        )
    }

    /// The application id (MF-3).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The application version (MF-4).
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// The `lattice:app` WIT package version named by `api` (MF-5).
    pub fn api_version(&self) -> &Version {
        &self.api
    }

    /// The `api` field text, `lattice:app@<version>`.
    pub fn api(&self) -> String {
        format!("{API_PREFIX}{}", self.api)
    }

    /// The instance mode (IM-1).
    pub fn instance_mode(&self) -> InstanceMode {
        self.instance_mode
    }

    /// The runner presence (MF-6).
    pub fn runner(&self) -> Runner {
        self.runner
    }

    /// The declared extension points, sorted byte-wise (MF-14).
    pub fn extension_points(&self) -> &[String] {
        &self.extensions
    }

    /// The declared spawn templates (MF-24, 1.1.0+).
    pub fn spawn(&self) -> &[SpawnTemplate] {
        &self.spawn
    }

    /// Alias of [`Manifest::spawn`].
    pub fn spawn_templates(&self) -> &[SpawnTemplate] {
        &self.spawn
    }

    /// The declared settings schemas (MF-25, 1.1.0+).
    pub fn settings(&self) -> &[SettingDecl] {
        &self.settings
    }

    /// The declared read-only query action names (MF-30, 1.1.0+).
    pub fn queries(&self) -> &[String] {
        &self.queries
    }

    /// The declared hard-coded capabilities (MF-32, 1.2.0+).
    pub fn capabilities(&self) -> &[CapabilityDecl] {
        &self.capabilities
    }

    /// The declared legacy `fs-read` resource strings, when declared.
    pub fn fs_read_resources(&self) -> Option<Vec<String>> {
        self.capabilities
            .iter()
            .find(|capability| capability.is_fs_read())
            .map(CapabilityDecl::legacy_fs_read_strings)
    }

    /// Whether this manifest uses the 1.1.0+ canonical layout and capability
    /// section acceptance rules (MF-8, MF-26).
    pub fn uses_v1_1_layout(&self) -> bool {
        api_version_supports_capabilities(&self.api)
    }

    /// Whether this manifest uses the 1.2.0 canonical layout and capability
    /// declarations (MF-8, MF-37).
    pub fn uses_v1_2_layout(&self) -> bool {
        api_version_supports_declarations(&self.api)
    }

    /// Whether this manifest uses the 1.3.0 async capability layout (MF-39).
    pub fn uses_v1_3_layout(&self) -> bool {
        api_version_supports_async_capabilities(&self.api)
    }
}

/// Whether a v1 host accepts `api_version`: no pre-release identifier
/// (MF-20), and semantic-version precedence `>=1.0.0` and `<2.0.0` (WR-4).
/// Whether an `api` string names an accepted 1.1.0+ version (MF-26, MF-31).
pub fn api_supports_capabilities(api: &str) -> bool {
    let Some(version) = api
        .strip_prefix(API_PREFIX)
        .and_then(parse_canonical_semver)
    else {
        return false;
    };
    api_version_supports_capabilities(&version)
}

fn api_version_supports_capabilities(api_version: &Version) -> bool {
    api_accepted(api_version)
        && api_version.major == 1
        && api_version.cmp_precedence(&Version::new(1, 1, 0)) != Ordering::Less
}

/// Whether an `api` string names an accepted 1.2.0+ version (MF-37).
pub fn api_supports_declarations(api: &str) -> bool {
    let Some(version) = api
        .strip_prefix(API_PREFIX)
        .and_then(parse_canonical_semver)
    else {
        return false;
    };
    api_version_supports_declarations(&version)
}

fn api_version_supports_declarations(api_version: &Version) -> bool {
    api_accepted(api_version)
        && api_version.major == 1
        && api_version.cmp_precedence(&Version::new(1, 2, 0)) != Ordering::Less
}

/// Whether an `api` string names an accepted 1.3.0+ version (MF-39).
pub fn api_supports_async_capabilities(api: &str) -> bool {
    let Some(version) = api
        .strip_prefix(API_PREFIX)
        .and_then(parse_canonical_semver)
    else {
        return false;
    };
    api_version_supports_async_capabilities(&version)
}

fn api_version_supports_async_capabilities(api_version: &Version) -> bool {
    api_accepted(api_version)
        && api_version.major == 1
        && api_version.cmp_precedence(&Version::new(1, 3, 0)) != Ordering::Less
}

fn api_accepted(api_version: &Version) -> bool {
    api_version.pre.is_empty()
        && api_version.cmp_precedence(&semver_of(MIN_ACCEPTED_WIT_VERSION)) != Ordering::Less
        && api_version.cmp_precedence(&semver_of(FIRST_REJECTED_WIT_VERSION)) == Ordering::Less
}

fn semver_of(version: PackageVersion) -> Version {
    Version::new(version.major(), version.minor(), version.patch())
}

/// Parses a semantic version whose canonical text is exactly `text`.
fn parse_canonical_semver(text: &str) -> Option<Version> {
    let version = Version::parse(text).ok()?;
    (version.to_string() == text).then_some(version)
}

fn parse_api(api: &str) -> Result<Version, PackageError> {
    let version = api
        .strip_prefix(API_PREFIX)
        .and_then(parse_canonical_semver)
        .ok_or(PackageError::InvalidApi)?;
    if !api_accepted(&version) {
        return Err(PackageError::UnsupportedApi);
    }
    Ok(version)
}

/// Extension checks in MF table order: point, order, duplicate, viewer-only.
fn validate_extensions(points: &[String], runner: Runner) -> Result<(), PackageError> {
    if points
        .iter()
        .any(|point| !EXTENSION_POINTS.contains(&point.as_str()))
    {
        return Err(PackageError::UnknownExtensionPoint);
    }
    if !points.is_sorted() {
        return Err(PackageError::UnsortedExtensions);
    }
    if points
        .windows(2)
        .any(|pair| matches!(pair, [earlier, later] if earlier == later))
    {
        return Err(PackageError::DuplicateExtension);
    }
    if runner == Runner::None && !points.is_empty() {
        return Err(PackageError::ExtensionsWithoutRunner);
    }
    Ok(())
}
