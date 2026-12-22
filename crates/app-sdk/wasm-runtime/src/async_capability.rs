//! Typed permission resources and fail-closed policy matching for the 1.3.0
//! async `fs` and `net` capabilities
//! (`docs/specs/app_sdk/15-wasm-runtime-capabilities.md`).

use serde::{Deserialize, Serialize};

use crate::bounds::{CAPABILITY_TARGET_MAX_BYTES, RELPATH_MAX_BYTES};
use crate::error::WasmRuntimeError;
use crate::fs::validate_rel_path;

mod authorize;
mod target;
#[cfg(test)]
mod tests;
mod timer;

pub use authorize::{
    FsAuthError, FsAuthorization, NetAuthError, NetAuthorization, NetRequired, OpenMode,
    RemoveMode, SeekWhence, authorize_fs, authorize_net,
};
pub use target::{
    NetError, NetTarget, canonicalize_fs_target, canonicalize_net_host, format_net_target,
    parse_net_target,
};
pub use timer::{ExportStage, TimerError, TimerGrant, TimerPolicy, TimerPort};

use target::is_canonical_absolute_path;

/// Resource declaration level (PERM-3).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ResourceLevel {
    /// Project-relative target; requires a bound project (0).
    Project,
    /// Host-absolute target or globally scoped target (1).
    Global,
}

impl ResourceLevel {
    /// Stable spelling used in manifests and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Global => "global",
        }
    }

    /// Parses the exact manifest spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "project" => Some(Self::Project),
            "global" => Some(Self::Global),
            _ => None,
        }
    }
}

/// Access mode of one permission resource (PERM-4).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AccessMode {
    /// Read-only access (0).
    Read,
    /// Write-only access (1).
    Write,
    /// Read and write access (2).
    ReadWrite,
    /// `statvfs` filesystem usage access (3).
    Statvfs,
}

impl AccessMode {
    /// Stable spelling used in manifests and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::ReadWrite => "read-write",
            Self::Statvfs => "statvfs",
        }
    }

    /// Parses the exact manifest spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            "read-write" => Some(Self::ReadWrite),
            "statvfs" => Some(Self::Statvfs),
            _ => None,
        }
    }

    /// Whether this granted access satisfies `required`.
    pub const fn permits(self, required: Self) -> bool {
        match required {
            Self::Read => matches!(self, Self::Read | Self::ReadWrite),
            Self::Write => matches!(self, Self::Write | Self::ReadWrite),
            Self::ReadWrite => matches!(self, Self::ReadWrite),
            Self::Statvfs => matches!(self, Self::Statvfs),
        }
    }
}

/// One canonical capability resource record `{level, target, access}`
/// (PERM-1, PERM-2).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CapabilityResource {
    level: ResourceLevel,
    target: String,
    access: AccessMode,
}

impl CapabilityResource {
    /// Creates one resource record after validating its target syntax.
    ///
    /// `capability` is `"fs"` or `"net"`; validation is capability-specific.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidCapabilityResource`] when the target is
    /// malformed or over bound.
    pub fn try_new(
        capability: &str,
        level: ResourceLevel,
        target: impl Into<String>,
        access: AccessMode,
    ) -> Result<Self, WasmRuntimeError> {
        let target = target.into();
        match capability {
            "fs-read" => {
                if level != ResourceLevel::Project || access != AccessMode::Read {
                    return Err(WasmRuntimeError::InvalidCapabilityResource);
                }
                validate_rel_path(&target)
                    .map_err(|_| WasmRuntimeError::InvalidCapabilityResource)?;
            }
            "fs" => {
                validate_fs_target(level, &target)?;
                // PERM-6: the root prefix grants filesystem usage only.
                if level == ResourceLevel::Global && target == "/" && access != AccessMode::Statvfs
                {
                    return Err(WasmRuntimeError::InvalidCapabilityResource);
                }
            }
            "net" => {
                if access == AccessMode::Statvfs {
                    return Err(WasmRuntimeError::InvalidCapabilityResource);
                }
                let parsed = parse_net_target(&target)?;
                let canonical = parsed.canonical();
                if canonical != target {
                    return Err(WasmRuntimeError::InvalidCapabilityResource);
                }
            }
            _ => return Err(WasmRuntimeError::InvalidCapabilityResource),
        }
        Ok(Self {
            level,
            target,
            access,
        })
    }

    /// Creates an unchecked record used by canonical wire decoding; callers
    /// validate it through [`validate_resource`].
    pub(crate) fn from_parts(level: ResourceLevel, target: String, access: AccessMode) -> Self {
        Self {
            level,
            target,
            access,
        }
    }

    /// The declaration level.
    pub const fn level(&self) -> ResourceLevel {
        self.level
    }

    /// The canonical target text.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// The declared access mode.
    pub const fn access(&self) -> AccessMode {
        self.access
    }
}

/// Validates one canonical capability resource record for `capability`.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidCapabilityResource`] when malformed.
pub fn validate_resource(
    capability: &str,
    level: ResourceLevel,
    target: &str,
    access: AccessMode,
) -> Result<(), WasmRuntimeError> {
    let built = CapabilityResource::try_new(capability, level, target, access)?;
    if built != CapabilityResource::from_parts(level, target.to_owned(), access) {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    Ok(())
}

/// Validates a canonical `fs` resource target.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidCapabilityResource`] when malformed.
pub fn validate_fs_target(level: ResourceLevel, target: &str) -> Result<(), WasmRuntimeError> {
    if target.len() > CAPABILITY_TARGET_MAX_BYTES || target.contains('\0') {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    match level {
        ResourceLevel::Project => {
            validate_rel_path(target).map_err(|_| WasmRuntimeError::InvalidCapabilityResource)
        }
        ResourceLevel::Global => {
            if !is_canonical_absolute_path(target) {
                return Err(WasmRuntimeError::InvalidCapabilityResource);
            }
            Ok(())
        }
    }
}

// Keep RELPATH_MAX_BYTES referenced in this module's bound checks.
const _: () = assert!(CAPABILITY_TARGET_MAX_BYTES >= RELPATH_MAX_BYTES);
