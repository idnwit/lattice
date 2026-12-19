//! Legacy 1.2.0 `project:<relpath-prefix>` resource parsing and matching
//! (MF-34, MF-36).

use lattice_wasm_runtime::{RelPath, validate_rel_path};

use crate::error::PackageError;

/// Prefix of every legacy project-scoped resource declaration (MF-34).
pub(super) const RESOURCE_PROJECT_PREFIX: &str = "project:";

/// Canonicalizes one authored legacy `project:<relpath-prefix>` resource
/// (MF-34).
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

/// Validates one canonical legacy resource string and returns it.
pub(super) fn validate_legacy_resource(resource: &str) -> Result<String, PackageError> {
    if canonicalize_resource(resource)? != resource {
        return Err(PackageError::InvalidResource);
    }
    Ok(resource.to_owned())
}

/// One parsed legacy `project:<prefix>` resource (MF-36, 1.2 only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourcePrefix {
    prefix: String,
}

impl ResourcePrefix {
    /// Parses one authored or canonical legacy resource string.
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
