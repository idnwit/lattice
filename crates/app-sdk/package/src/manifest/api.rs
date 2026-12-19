//! Manifest version acceptance, layout predicates, and extension checks.

use std::cmp::Ordering;

use lattice_wasm_runtime::{
    FIRST_REJECTED_WIT_VERSION, MIN_ACCEPTED_WIT_VERSION, PackageVersion,
    TIMER_MIN_INTERVAL_FLOOR_MS,
};
use semver::Version;

use crate::capabilities::CapabilityDecl;
use crate::error::PackageError;

use super::{EXTENSION_POINTS, Runner};

/// Prefix of the `api` field: the WIT package id of WR-1 and `@` (MF-5).
pub(super) const API_PREFIX: &str = "lattice:app@";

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

pub(super) fn api_version_supports_capabilities(api_version: &Version) -> bool {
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

pub(super) fn api_version_supports_declarations(api_version: &Version) -> bool {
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

pub(super) fn api_version_supports_async_capabilities(api_version: &Version) -> bool {
    api_accepted(api_version)
        && api_version.major == 1
        && api_version.cmp_precedence(&Version::new(1, 3, 0)) != Ordering::Less
}

/// Whether an `api` string names an accepted 1.4.0+ version (MF-59).
pub fn api_supports_timer(api: &str) -> bool {
    let Some(version) = api
        .strip_prefix(API_PREFIX)
        .and_then(parse_canonical_semver)
    else {
        return false;
    };
    api_version_supports_timer(&version)
}

pub(super) fn api_version_supports_timer(api_version: &Version) -> bool {
    api_accepted(api_version)
        && api_version.major == 1
        && api_version.cmp_precedence(&Version::new(1, 4, 0)) != Ordering::Less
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
pub(super) fn parse_canonical_semver(text: &str) -> Option<Version> {
    let version = Version::parse(text).ok()?;
    (version.to_string() == text).then_some(version)
}

pub(super) fn parse_api(api: &str) -> Result<Version, PackageError> {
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
pub(super) fn validate_extensions(points: &[String], runner: Runner) -> Result<(), PackageError> {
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

pub(super) fn validate_tick_interval(
    tick_interval_ms: Option<u64>,
    capabilities: &[CapabilityDecl],
) -> Result<(), PackageError> {
    let Some(tick) = tick_interval_ms else {
        return Ok(());
    };
    if tick < TIMER_MIN_INTERVAL_FLOOR_MS {
        return Err(PackageError::InvalidCapability);
    }
    if let Some(policy) = capabilities.iter().find_map(CapabilityDecl::timer_policy)
        && tick < policy.min_interval_ms()
    {
        return Err(PackageError::InvalidCapability);
    }
    Ok(())
}
