//! Filesystem and network authorization matching and handle modes.

use std::fmt;

use crate::fs::{RelPath, validate_rel_path};

use super::target::{canonicalize_net_host, is_canonical_absolute_path, parse_net_target};
use super::{AccessMode, CapabilityResource, ResourceLevel};

/// One authorized filesystem request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsAuthorization {
    level: ResourceLevel,
    target: String,
    access: AccessMode,
    relative: RelPath,
}

impl FsAuthorization {
    /// The matched resource level.
    pub const fn level(&self) -> ResourceLevel {
        self.level
    }

    /// The matched canonical target prefix.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// The matched access mode.
    pub const fn access(&self) -> AccessMode {
        self.access
    }

    /// The path relative to the matched target root.
    pub fn relative(&self) -> &RelPath {
        &self.relative
    }
}

/// Outcome of filesystem policy evaluation.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum FsAuthError {
    /// Malformed or noncanonical request path.
    InvalidPath,
    /// No project is bound for a project-level request.
    NoProject,
    /// No declared resource permits the request and access.
    Denied,
}

/// Evaluates every declared `fs` resource for one request path and access
/// (PERM-5 to PERM-9).
///
/// A path starting with `/` is a global request; every other path is a
/// project-relative request.
///
/// # Errors
///
/// [`FsAuthError`] when the path is malformed or no resource permits it.
pub fn authorize_fs(
    resources: &[CapabilityResource],
    project_bound: bool,
    requested: &str,
    required: AccessMode,
) -> Result<FsAuthorization, FsAuthError> {
    if requested.starts_with('/') {
        if !is_canonical_absolute_path(requested) {
            return Err(FsAuthError::InvalidPath);
        }
        authorize_global_fs(resources, requested, required)
    } else {
        validate_rel_path(requested).map_err(|_| FsAuthError::InvalidPath)?;
        if !project_bound {
            return Err(FsAuthError::NoProject);
        }
        authorize_project_fs(resources, requested, required)
    }
}

fn authorize_project_fs(
    resources: &[CapabilityResource],
    requested: &str,
    required: AccessMode,
) -> Result<FsAuthorization, FsAuthError> {
    let mut best: Option<&CapabilityResource> = None;
    for resource in resources {
        if resource.level() != ResourceLevel::Project || !resource.access().permits(required) {
            continue;
        }
        if rel_prefix_permits(resource.target(), requested)
            && best.is_none_or(|current| resource.target().len() > current.target().len())
        {
            best = Some(resource);
        }
    }
    let Some(resource) = best else {
        return Err(FsAuthError::Denied);
    };
    let relative =
        relative_under_registered(resource.target(), requested).ok_or(FsAuthError::InvalidPath)?;
    Ok(FsAuthorization {
        level: ResourceLevel::Project,
        target: resource.target().to_owned(),
        access: resource.access(),
        relative: RelPath::try_new(relative).map_err(|_| FsAuthError::InvalidPath)?,
    })
}

fn authorize_global_fs(
    resources: &[CapabilityResource],
    requested: &str,
    required: AccessMode,
) -> Result<FsAuthorization, FsAuthError> {
    let mut best: Option<&CapabilityResource> = None;
    for resource in resources {
        if resource.level() != ResourceLevel::Global || !resource.access().permits(required) {
            continue;
        }
        if abs_prefix_permits(resource.target(), requested)
            && best.is_none_or(|current| resource.target().len() > current.target().len())
        {
            best = Some(resource);
        }
    }
    let Some(resource) = best else {
        return Err(FsAuthError::Denied);
    };
    let relative =
        relative_under_registered(resource.target(), requested).ok_or(FsAuthError::InvalidPath)?;
    Ok(FsAuthorization {
        level: ResourceLevel::Global,
        target: resource.target().to_owned(),
        access: resource.access(),
        relative: RelPath::try_new(relative).map_err(|_| FsAuthError::InvalidPath)?,
    })
}

fn rel_prefix_permits(prefix: &str, requested: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    requested == prefix
        || requested
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn abs_prefix_permits(prefix: &str, requested: &str) -> bool {
    if prefix == "/" {
        return is_canonical_absolute_path(requested);
    }
    requested == prefix
        || requested
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn relative_under_registered(prefix: &str, requested: &str) -> Option<String> {
    if prefix.is_empty() {
        return Some(requested.to_owned());
    }
    if prefix == "/" {
        if requested == "/" {
            return Some(String::new());
        }
        return requested.strip_prefix('/').map(str::to_owned);
    }
    if requested == prefix {
        return Some(String::new());
    }
    let rest = requested.strip_prefix(prefix)?;
    rest.strip_prefix('/').map(str::to_owned)
}

/// Network operation access requirement.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum NetRequired {
    /// Establishing one outbound connection.
    Connect,
    /// Reading from an established stream.
    Read,
    /// Writing to or shutting down an established stream.
    Write,
}

/// One authorized network target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetAuthorization {
    level: ResourceLevel,
    target: String,
    access: AccessMode,
}

impl NetAuthorization {
    /// The matched resource level.
    pub const fn level(&self) -> ResourceLevel {
        self.level
    }

    /// The matched canonical target text.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// The matched access mode.
    pub const fn access(&self) -> AccessMode {
        self.access
    }
}

/// Outcome of network policy evaluation.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum NetAuthError {
    /// Invalid host or port.
    InvalidTarget,
    /// No project is bound for a project-level target.
    NoProject,
    /// No declared resource permits the request.
    Denied,
}

/// Evaluates every declared `net` resource for one request (PERM-10, PERM-11).
///
/// # Errors
///
/// [`NetAuthError`] when the target is malformed or no resource permits it.
pub fn authorize_net(
    resources: &[CapabilityResource],
    project_bound: bool,
    host: &str,
    port: u16,
    required: NetRequired,
) -> Result<NetAuthorization, NetAuthError> {
    let canonical_host = canonicalize_net_host(host).map_err(|_| NetAuthError::InvalidTarget)?;
    if port == 0 {
        return Err(NetAuthError::InvalidTarget);
    }
    let (best, blocked_by_binding) =
        find_net_grant(resources, project_bound, &canonical_host, port, required);
    let Some(resource) = best else {
        if blocked_by_binding {
            return Err(NetAuthError::NoProject);
        }
        return Err(NetAuthError::Denied);
    };
    Ok(NetAuthorization {
        level: resource.level(),
        target: resource.target().to_owned(),
        access: resource.access(),
    })
}

fn find_net_grant<'a>(
    resources: &'a [CapabilityResource],
    project_bound: bool,
    host: &str,
    port: u16,
    required: NetRequired,
) -> (Option<&'a CapabilityResource>, bool) {
    let mut best: Option<&CapabilityResource> = None;
    let mut blocked = false;
    for resource in resources {
        if !net_access_permits(resource.access(), required) {
            continue;
        }
        let Ok(target) = parse_net_target(resource.target()) else {
            continue;
        };
        if target.host() != host || target.port() != port {
            continue;
        }
        if resource.level() == ResourceLevel::Project && !project_bound {
            blocked = true;
            continue;
        }
        if best.is_none_or(|current| {
            resource.level() == ResourceLevel::Project && current.level() == ResourceLevel::Global
        }) {
            best = Some(resource);
        }
    }
    (best, blocked)
}

const fn net_access_permits(granted: AccessMode, required: NetRequired) -> bool {
    match required {
        NetRequired::Connect => !matches!(granted, AccessMode::Statvfs),
        NetRequired::Read => granted.permits(AccessMode::Read),
        NetRequired::Write => granted.permits(AccessMode::Write),
    }
}

/// Open mode of one filesystem handle.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum OpenMode {
    /// Read-only.
    Read,
    /// Write-only, creating or truncating the file.
    Write,
    /// Read and write.
    ReadWrite,
}

impl OpenMode {
    /// Required read permission for this mode, when any.
    pub const fn needs_read(self) -> bool {
        matches!(self, Self::Read | Self::ReadWrite)
    }

    /// Whether this mode permits writes.
    pub const fn needs_write(self) -> bool {
        matches!(self, Self::Write | Self::ReadWrite)
    }
}

/// Seek origin of one filesystem handle.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum SeekWhence {
    /// Relative to the start of the file.
    Start,
    /// Relative to the current cursor.
    Current,
    /// Relative to the end of the file.
    End,
}

/// Remove mode.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum RemoveMode {
    /// Host-defined trash.
    Trash,
    /// Permanent removal.
    Permanent,
}

impl fmt::Display for FsAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath => f.write_str("invalid_path"),
            Self::NoProject => f.write_str("no_project"),
            Self::Denied => f.write_str("denied"),
        }
    }
}

impl fmt::Display for NetAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTarget => f.write_str("invalid_target"),
            Self::NoProject => f.write_str("no_project"),
            Self::Denied => f.write_str("denied"),
        }
    }
}
