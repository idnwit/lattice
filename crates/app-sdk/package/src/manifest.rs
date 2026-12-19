//! The validated v1 manifest of `docs/specs/app_sdk/12-package-manifest.md`.

use lattice_wasm_runtime::{TimerPolicy, is_valid_app_id};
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

mod api;

use api::{
    API_PREFIX, api_version_supports_async_capabilities, api_version_supports_capabilities,
    api_version_supports_declarations, api_version_supports_timer, parse_api,
    parse_canonical_semver, validate_extensions, validate_tick_interval,
};
pub use api::{
    api_supports_async_capabilities, api_supports_capabilities, api_supports_declarations,
    api_supports_timer,
};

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
    tick_interval_ms: Option<u64>,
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
    #[expect(clippy::too_many_arguments, reason = "MF-8 layout order")]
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
            None,
            |_| Ok(()),
        )
    }

    /// Full validated manifest constructor with the internal MF-6 hook.
    #[expect(clippy::too_many_arguments, reason = "MF-8/MF-73 layout order")]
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
        tick_interval_ms: Option<u64>,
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
        if tick_interval_ms.is_some() && !api_version_supports_timer(&api) {
            return Err(PackageError::InvalidManifest);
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
        validate_tick_interval(tick_interval_ms, &capabilities)?;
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
            tick_interval_ms,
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
    #[expect(clippy::too_many_arguments, reason = "1.2.0 MF-8 layout order")]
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
            None,
            |_| Ok(()),
        )
    }

    /// Validates a 1.4.0 manifest including optional `[runner].tick_interval_ms`
    /// (MF-59 through MF-68).
    ///
    /// # Errors
    ///
    /// The [`PackageError`] of the first failed check.
    #[expect(clippy::too_many_arguments, reason = "1.4.0 MF-8/MF-73 layout order")]
    pub fn try_new_v1_4(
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
        tick_interval_ms: Option<u64>,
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
            tick_interval_ms,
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

    /// Whether this manifest uses the 1.1.0+ canonical layout (MF-8, MF-26).
    pub fn uses_v1_1_layout(&self) -> bool {
        api_version_supports_capabilities(&self.api)
    }

    /// Whether this manifest uses the 1.2.0 canonical layout (MF-8, MF-37).
    pub fn uses_v1_2_layout(&self) -> bool {
        api_version_supports_declarations(&self.api)
    }

    /// Whether this manifest uses the 1.3.0 async capability layout (MF-39).
    pub fn uses_v1_3_layout(&self) -> bool {
        api_version_supports_async_capabilities(&self.api)
    }

    /// Whether this manifest uses the 1.4.0 timer and tick layout (MF-70).
    pub fn uses_v1_4_layout(&self) -> bool {
        api_version_supports_timer(&self.api)
    }

    /// Optional periodic host tick interval in milliseconds (MF-65).
    pub const fn tick_interval_ms(&self) -> Option<u64> {
        self.tick_interval_ms
    }

    /// Resolved policy of the declared `timer` capability, if present (MF-72).
    pub fn timer_policy(&self) -> Option<TimerPolicy> {
        self.capabilities
            .iter()
            .find_map(CapabilityDecl::timer_policy)
    }
}
