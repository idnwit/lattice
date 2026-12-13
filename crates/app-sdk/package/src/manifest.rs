//! The validated v1 manifest of `docs/specs/app_sdk/12-package-manifest.md`.

use std::cmp::Ordering;

use lattice_wasm_runtime::{
    FIRST_REJECTED_WIT_VERSION, MIN_ACCEPTED_WIT_VERSION, PackageVersion, is_valid_app_id,
};
use lattice_workspace::IDIR_MAX_APP_BYTES;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::error::PackageError;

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
        Self::try_new_checked(id, version, api, instance_mode, runner, extensions, |_| {
            Ok(())
        })
    }

    /// [`Manifest::try_new`] with `runner_module` run at the MF-6 row of the
    /// validation table: after the scoped-mode check, before the extension
    /// checks.
    pub(crate) fn try_new_checked(
        id: String,
        version: &str,
        api: &str,
        instance_mode: InstanceMode,
        runner: Runner,
        extensions: Vec<String>,
        runner_module: impl FnOnce(Runner) -> Result<(), PackageError>,
    ) -> Result<Self, PackageError> {
        if !is_valid_app_id(&id) || id.len() > IDIR_MAX_APP_BYTES {
            return Err(PackageError::InvalidAppId);
        }
        let version = parse_canonical_semver(version).ok_or(PackageError::InvalidVersion)?;
        let api = parse_api(api)?;
        if instance_mode.is_scoped() && runner == Runner::None {
            return Err(PackageError::ScopedModeWithoutRunner);
        }
        runner_module(runner)?;
        validate_extensions(&extensions, runner)?;
        Ok(Self {
            id,
            version,
            api,
            instance_mode,
            runner,
            extensions,
        })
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
}

/// Whether a v1 host accepts `api_version`: no pre-release identifier
/// (MF-20), and semantic-version precedence `>=1.0.0` and `<2.0.0` (WR-4).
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
