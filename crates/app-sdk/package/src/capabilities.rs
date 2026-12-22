//! Hard-coded capability and resource declarations of MF-32 through MF-45.

use lattice_wasm_runtime::{
    AccessMode, CapabilityResource, MAX_CAPABILITY_RESOURCES, ResourceLevel, TimerPolicy,
    canonicalize_fs_target, parse_net_target, validate_resource,
};
use serde::{Deserialize, Serialize};

use crate::error::PackageError;

mod legacy;
use legacy::{RESOURCE_PROJECT_PREFIX, validate_legacy_resource};
pub use legacy::{ResourcePrefix, canonicalize_resource};

/// Legacy 1.2 read-only filesystem capability name (MF-33).
pub(crate) const CAPABILITY_FS_READ: &str = "fs-read";

/// 1.3 read/write filesystem capability name.
pub(crate) const CAPABILITY_FS: &str = "fs";

/// 1.3 outbound TCP capability name.
pub(crate) const CAPABILITY_NET: &str = "net";

/// 1.4 async timer capability name (MF-60).
pub(crate) const CAPABILITY_TIMER: &str = "timer";

/// One validated `CapabilityDecl` record `{name, resources}` (MF-32, MF-39) or
/// 1.4 `timer` policy record `{name, min_interval_ms, max_active}` (MF-72).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityDecl {
    name: String,
    resources: Vec<CapabilityResource>,
    #[serde(skip)]
    timer_policy: Option<TimerPolicy>,
}

impl CapabilityDecl {
    /// Creates one 1.3 capability declaration after validating its rules.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
    pub fn try_new(name: String, resources: Vec<CapabilityResource>) -> Result<Self, PackageError> {
        if !matches!(name.as_str(), CAPABILITY_FS | CAPABILITY_NET) {
            return Err(PackageError::InvalidCapability);
        }
        validate_capability_resources(&name, &resources)?;
        Ok(Self {
            name,
            resources,
            timer_policy: None,
        })
    }

    /// Creates one 1.4 `timer` capability declaration (MF-61 through MF-63).
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] when the policy bounds are invalid.
    pub fn timer(policy: TimerPolicy) -> Result<Self, PackageError> {
        TimerPolicy::try_new(policy.min_interval_ms(), policy.max_active())
            .map_err(|_| PackageError::InvalidCapability)?;
        Ok(Self {
            name: CAPABILITY_TIMER.to_owned(),
            resources: Vec::new(),
            timer_policy: Some(policy),
        })
    }

    /// Creates one legacy 1.2 `fs-read` declaration from authored
    /// `project:<relpath-prefix>` strings.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
    pub fn fs_read(resources: Vec<String>) -> Result<Self, PackageError> {
        if resources.is_empty() || resources.len() > MAX_CAPABILITY_RESOURCES {
            return Err(PackageError::InvalidCapability);
        }
        let mut structured = Vec::with_capacity(resources.len());
        for resource in resources {
            let canonical = validate_legacy_resource(&resource)?;
            let target = canonical
                .strip_prefix(RESOURCE_PROJECT_PREFIX)
                .unwrap_or_default()
                .to_owned();
            structured.push(
                CapabilityResource::try_new(
                    CAPABILITY_FS_READ,
                    ResourceLevel::Project,
                    target,
                    AccessMode::Read,
                )
                .map_err(|_| PackageError::InvalidResource)?,
            );
        }
        Ok(Self {
            name: CAPABILITY_FS_READ.to_owned(),
            resources: structured,
            timer_policy: None,
        })
    }

    /// Creates one legacy 1.2 declaration from canonical resource strings.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
    pub fn try_new_legacy(name: String, resources: Vec<String>) -> Result<Self, PackageError> {
        if name != CAPABILITY_FS_READ {
            return Err(PackageError::InvalidCapability);
        }
        Self::fs_read(resources)
    }

    /// Creates one 1.3 `fs` declaration.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
    pub fn fs(resources: Vec<CapabilityResource>) -> Result<Self, PackageError> {
        Self::try_new(CAPABILITY_FS.to_owned(), resources)
    }

    /// Creates one 1.3 `net` declaration.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
    pub fn net(resources: Vec<CapabilityResource>) -> Result<Self, PackageError> {
        Self::try_new(CAPABILITY_NET.to_owned(), resources)
    }

    /// The capability name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The canonical sorted resources.
    pub fn resources(&self) -> &[CapabilityResource] {
        &self.resources
    }

    /// Whether this declaration names legacy `fs-read`.
    pub(crate) fn is_fs_read(&self) -> bool {
        self.name == CAPABILITY_FS_READ
    }

    /// Whether this declaration names 1.4 `timer`.
    pub const fn is_timer(&self) -> bool {
        self.timer_policy.is_some()
    }

    /// The resolved timer policy when this declaration is `timer` (MF-72).
    pub const fn timer_policy(&self) -> Option<TimerPolicy> {
        self.timer_policy
    }

    /// Legacy `project:<prefix>` strings for a `fs-read` declaration.
    pub(crate) fn legacy_fs_read_strings(&self) -> Vec<String> {
        self.resources
            .iter()
            .map(|resource| format!("{RESOURCE_PROJECT_PREFIX}{}", resource.target()))
            .collect()
    }
}

/// Validates capability declaration rules for the manifest version `api`.
///
/// # Errors
///
/// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
pub fn validate_capability_rules_for_api(
    api_major: u64,
    api_minor: u64,
    capabilities: &[CapabilityDecl],
) -> Result<(), PackageError> {
    if api_major == 1 && api_minor >= 4 {
        capabilities.iter().try_for_each(validate_v1_4_capability)
    } else if api_major == 1 && api_minor >= 3 {
        capabilities.iter().try_for_each(validate_v1_3_capability)
    } else {
        capabilities.iter().try_for_each(validate_v1_2_capability)
    }
}

fn validate_v1_4_capability(capability: &CapabilityDecl) -> Result<(), PackageError> {
    if capability.name() == CAPABILITY_TIMER {
        let Some(policy) = capability.timer_policy else {
            return Err(PackageError::InvalidCapability);
        };
        if !capability.resources().is_empty() {
            return Err(PackageError::InvalidCapability);
        }
        TimerPolicy::try_new(policy.min_interval_ms(), policy.max_active())
            .map_err(|_| PackageError::InvalidCapability)?;
        return Ok(());
    }
    if capability.timer_policy.is_some() {
        return Err(PackageError::InvalidCapability);
    }
    validate_resource_capability(capability, true)
}

fn validate_v1_3_capability(capability: &CapabilityDecl) -> Result<(), PackageError> {
    validate_resource_capability(capability, false)
}

fn validate_resource_capability(
    capability: &CapabilityDecl,
    allow_statvfs: bool,
) -> Result<(), PackageError> {
    let name = capability.name();
    if capability.timer_policy.is_some()
        || resources_empty_or_over(capability.resources())
        || !matches!(name, CAPABILITY_FS | CAPABILITY_NET)
    {
        return Err(PackageError::InvalidCapability);
    }
    let statvfs_granted = capability
        .resources()
        .iter()
        .any(|resource| resource.access() == AccessMode::Statvfs);
    if statvfs_granted && (!allow_statvfs || name != CAPABILITY_FS) {
        return Err(PackageError::InvalidResource);
    }
    validate_capability_resources(name, capability.resources())
}

fn validate_v1_2_capability(capability: &CapabilityDecl) -> Result<(), PackageError> {
    if resources_empty_or_over(capability.resources()) || capability.name() != CAPABILITY_FS_READ {
        return Err(PackageError::InvalidCapability);
    }
    validate_legacy_fs_read_resources(capability.resources())
}

fn validate_legacy_fs_read_resources(
    resources: &[lattice_wasm_runtime::CapabilityResource],
) -> Result<(), PackageError> {
    for resource in resources {
        if resource.level() != ResourceLevel::Project || resource.access() != AccessMode::Read {
            return Err(PackageError::InvalidResource);
        }
        validate_resource(
            CAPABILITY_FS_READ,
            resource.level(),
            resource.target(),
            resource.access(),
        )
        .map_err(|_| PackageError::InvalidResource)?;
    }
    Ok(())
}

/// Validates all known 1.4 capability names and resource syntax.
///
/// # Errors
///
/// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
pub fn validate_capability_rules(capabilities: &[CapabilityDecl]) -> Result<(), PackageError> {
    for capability in capabilities {
        match capability.name() {
            CAPABILITY_TIMER | CAPABILITY_FS | CAPABILITY_NET => {
                validate_v1_4_capability(capability)?;
            }
            CAPABILITY_FS_READ => validate_v1_2_capability(capability)?,
            _ => return Err(PackageError::InvalidCapability),
        }
    }
    Ok(())
}

fn resources_empty_or_over(resources: &[CapabilityResource]) -> bool {
    resources.is_empty() || resources.len() > MAX_CAPABILITY_RESOURCES
}

fn validate_capability_resources(
    capability: &str,
    resources: &[CapabilityResource],
) -> Result<(), PackageError> {
    if resources.is_empty() || resources.len() > MAX_CAPABILITY_RESOURCES {
        return Err(PackageError::InvalidCapability);
    }
    for resource in resources {
        validate_resource(
            capability,
            resource.level(),
            resource.target(),
            resource.access(),
        )
        .map_err(|_| PackageError::InvalidResource)?;
    }
    Ok(())
}

/// Validates canonical capability and resource order and uniqueness (MF-35).
///
/// # Errors
///
/// [`PackageError::UnsortedCapabilities`],
/// [`PackageError::DuplicateCapability`], [`PackageError::UnsortedResources`],
/// or [`PackageError::DuplicateResource`].
pub fn validate_capability_order(capabilities: &[CapabilityDecl]) -> Result<(), PackageError> {
    if !capabilities
        .windows(2)
        .all(|pair| pair[0].name() <= pair[1].name())
    {
        return Err(PackageError::UnsortedCapabilities);
    }
    if capabilities
        .windows(2)
        .any(|pair| pair[0].name() == pair[1].name())
    {
        return Err(PackageError::DuplicateCapability);
    }
    for capability in capabilities {
        let resources = capability.resources();
        if !resources.windows(2).all(|pair| pair[0] <= pair[1]) {
            return Err(PackageError::UnsortedResources);
        }
        if resources.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(PackageError::DuplicateResource);
        }
    }
    Ok(())
}

/// Canonicalizes one authored 1.3 capability target for `capability`.
///
/// # Errors
///
/// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
pub fn canonicalize_target(
    capability: &str,
    level: ResourceLevel,
    target: &str,
) -> Result<String, PackageError> {
    match capability {
        CAPABILITY_FS => {
            canonicalize_fs_target(level, target).map_err(|_| PackageError::InvalidResource)
        }
        CAPABILITY_NET => {
            let parsed = parse_net_target(target).map_err(|_| PackageError::InvalidResource)?;
            Ok(parsed.canonical())
        }
        _ => Err(PackageError::InvalidCapability),
    }
}
