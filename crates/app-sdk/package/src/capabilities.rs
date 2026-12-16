//! Hard-coded capability and resource declarations of MF-32 through MF-38.

use lattice_wasm_runtime::{RelPath, validate_rel_path};
use serde::{Deserialize, Serialize};

use crate::error::PackageError;

/// The only capability name known to v1 manifests (MF-33).
const CAPABILITY_FS_READ: &str = "fs-read";

/// Prefix of every project-scoped resource declaration (MF-34).
const RESOURCE_PROJECT_PREFIX: &str = "project:";

/// One validated `CapabilityDecl` record `{name, resources}` (MF-32).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityDecl {
    name: String,
    resources: Vec<String>,
}

impl CapabilityDecl {
    /// Creates one capability declaration after validating its rules.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
    pub fn try_new(name: String, resources: Vec<String>) -> Result<Self, PackageError> {
        validate_capability_declaration(&name, &resources)?;
        Ok(Self { name, resources })
    }

    /// Creates one `fs-read` declaration over canonical resources.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
    pub fn fs_read(resources: Vec<String>) -> Result<Self, PackageError> {
        Self::try_new(CAPABILITY_FS_READ.to_owned(), resources)
    }

    /// The capability name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The canonical sorted resources.
    pub fn resources(&self) -> &[String] {
        &self.resources
    }

    /// Whether this declaration names `fs-read`.
    pub(crate) fn is_fs_read(&self) -> bool {
        self.name == CAPABILITY_FS_READ
    }
}

/// Validates capability declaration rules: known name and nonempty resources.
///
/// # Errors
///
/// [`PackageError::InvalidCapability`] or [`PackageError::InvalidResource`].
pub fn validate_capability_rules(capabilities: &[CapabilityDecl]) -> Result<(), PackageError> {
    for capability in capabilities {
        validate_capability_declaration(capability.name(), capability.resources())?;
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

/// Canonicalizes one authored `project:<relpath-prefix>` resource (MF-34).
///
/// An empty prefix or `/` canonicalizes to `project:`. A leading `/` before
/// a valid prefix is dropped to produce the canonical `project:<prefix>` form.
///
/// # Errors
///
/// [`PackageError::InvalidResource`] for a malformed resource.
pub fn canonicalize_resource(resource: &str) -> Result<String, PackageError> {
    let rest = resource
        .strip_prefix(RESOURCE_PROJECT_PREFIX)
        .ok_or(PackageError::InvalidResource)?;
    if rest.is_empty() || rest == "/" {
        return Ok(RESOURCE_PROJECT_PREFIX.to_owned());
    }
    let prefix = rest.strip_prefix('/').unwrap_or(rest);
    validate_rel_path(prefix).map_err(|_| PackageError::InvalidResource)?;
    Ok(format!("{RESOURCE_PROJECT_PREFIX}{prefix}"))
}

fn validate_capability_declaration(name: &str, resources: &[String]) -> Result<(), PackageError> {
    if name != CAPABILITY_FS_READ || resources.is_empty() {
        return Err(PackageError::InvalidCapability);
    }
    for resource in resources {
        validate_resource(resource)?;
    }
    Ok(())
}

/// Validates one canonical resource string (MF-34).
///
/// # Errors
///
/// [`PackageError::InvalidResource`] for malformed or non-canonical text.
fn validate_resource(resource: &str) -> Result<(), PackageError> {
    if canonicalize_resource(resource)? != resource {
        return Err(PackageError::InvalidResource);
    }
    Ok(())
}

/// One parsed canonical `project:<prefix>` resource (MF-36).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourcePrefix {
    prefix: String,
}

impl ResourcePrefix {
    /// Parses one authored or canonical resource string.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidResource`] for a malformed resource.
    pub fn parse(resource: &str) -> Result<Self, PackageError> {
        let canonical = canonicalize_resource(resource)?;
        let prefix = canonical
            .strip_prefix(RESOURCE_PROJECT_PREFIX)
            .unwrap_or_default()
            .to_owned();
        Ok(Self { prefix })
    }

    /// Whether `path` is equal to or beneath this resource prefix (MF-36).
    pub fn permits(&self, path: &RelPath) -> bool {
        if self.prefix.is_empty() {
            return true;
        }
        let text = path.as_str();
        text == self.prefix
            || text
                .strip_prefix(&self.prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}
