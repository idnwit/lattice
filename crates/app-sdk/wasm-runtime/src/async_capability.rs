//! Typed permission resources and fail-closed policy matching for the 1.3.0
//! async `fs` and `net` capabilities
//! (`docs/specs/app_sdk/15-wasm-runtime-capabilities.md`).

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::bounds::{CAPABILITY_TARGET_MAX_BYTES, NET_HOST_MAX_BYTES, RELPATH_MAX_BYTES};
use crate::error::WasmRuntimeError;
use crate::fs::{RelPath, validate_rel_path};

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
}

impl AccessMode {
    /// Stable spelling used in manifests and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::ReadWrite => "read-write",
        }
    }

    /// Parses the exact manifest spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            "read-write" => Some(Self::ReadWrite),
            _ => None,
        }
    }

    /// Whether this granted access satisfies `required`.
    pub const fn permits(self, required: Self) -> bool {
        match required {
            Self::Read => matches!(self, Self::Read | Self::ReadWrite),
            Self::Write => matches!(self, Self::Write | Self::ReadWrite),
            Self::ReadWrite => matches!(self, Self::ReadWrite),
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
            "fs" => validate_fs_target(level, &target)?,
            "net" => {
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

fn is_canonical_absolute_path(path: &str) -> bool {
    if !path.starts_with('/')
        || path == "/"
        || path.ends_with('/')
        || path.len() > CAPABILITY_TARGET_MAX_BYTES
        || path.contains('\0')
    {
        return false;
    }
    !path[1..]
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
}

/// Canonicalizes an authored `fs` target.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidCapabilityResource`] when malformed.
pub fn canonicalize_fs_target(
    level: ResourceLevel,
    target: &str,
) -> Result<String, WasmRuntimeError> {
    if target.len() > CAPABILITY_TARGET_MAX_BYTES || target.contains('\0') {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    match level {
        ResourceLevel::Project => {
            if target.is_empty() || target == "/" {
                return Ok(String::new());
            }
            let trimmed = target.strip_prefix('/').unwrap_or(target);
            let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
            validate_rel_path(trimmed).map_err(|_| WasmRuntimeError::InvalidCapabilityResource)?;
            Ok(trimmed.to_owned())
        }
        ResourceLevel::Global => {
            if !target.starts_with('/') {
                return Err(WasmRuntimeError::InvalidCapabilityResource);
            }
            let trimmed = target.trim_end_matches('/');
            if trimmed.is_empty() || trimmed == "/" {
                return Err(WasmRuntimeError::InvalidCapabilityResource);
            }
            if !is_canonical_absolute_path(trimmed) {
                return Err(WasmRuntimeError::InvalidCapabilityResource);
            }
            Ok(trimmed.to_owned())
        }
    }
}

/// A parsed canonical network target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetTarget {
    host: String,
    port: u16,
}

impl NetTarget {
    /// Builds a target after canonical host and port validation.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidCapabilityResource`] when malformed.
    pub fn try_new(host: &str, port: u16) -> Result<Self, WasmRuntimeError> {
        if port == 0 {
            return Err(WasmRuntimeError::InvalidCapabilityResource);
        }
        let host = canonicalize_net_host(host)?;
        Ok(Self { host, port })
    }

    /// The canonical host text.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port.
    pub const fn port(&self) -> u16 {
        self.port
    }

    /// The canonical manifest target spelling.
    pub fn canonical(&self) -> String {
        format_net_target(&self.host, self.port)
    }

    /// Whether this is an IP literal.
    pub fn is_ip_literal(&self) -> bool {
        IpAddr::from_str(&self.host).is_ok()
    }
}

/// Formats a canonical host and port as a manifest target.
pub fn format_net_target(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Parses one canonical net target `[host]:port` or `host:port`.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidCapabilityResource`] when malformed.
pub fn parse_net_target(target: &str) -> Result<NetTarget, WasmRuntimeError> {
    if target.len() > NET_HOST_MAX_BYTES + 8 || target.contains('\0') {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    let (host, port_text) = split_host_port(target)?;
    if port_text.is_empty() || port_text.len() > 5 || !port_text.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    if port_text.len() > 1 && port_text.starts_with('0') {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    let port = port_text
        .parse::<u16>()
        .map_err(|_| WasmRuntimeError::InvalidCapabilityResource)?;
    NetTarget::try_new(host, port)
}

fn split_host_port(target: &str) -> Result<(&str, &str), WasmRuntimeError> {
    if let Some(rest) = target.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or(WasmRuntimeError::InvalidCapabilityResource)?;
        let port = after
            .strip_prefix(':')
            .ok_or(WasmRuntimeError::InvalidCapabilityResource)?;
        return Ok((host, port));
    }
    let (host, port) = target
        .rsplit_once(':')
        .ok_or(WasmRuntimeError::InvalidCapabilityResource)?;
    if host.contains(':') {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    Ok((host, port))
}

/// Canonicalizes one requested host text for `net-host.connect`.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidCapabilityResource`] when malformed.
pub fn canonicalize_net_host(host: &str) -> Result<String, WasmRuntimeError> {
    if host.is_empty() || host.len() > NET_HOST_MAX_BYTES || host.contains('\0') {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    if let Ok(ip) = IpAddr::from_str(host) {
        return Ok(ip.to_string());
    }
    if host
        .bytes()
        .any(|b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b'.'))
    {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    let lower = host.to_ascii_lowercase();
    if lower.starts_with('.') || lower.ends_with('.') || lower.contains("..") {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    for label in lower.split('.') {
        if label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-') {
            return Err(WasmRuntimeError::InvalidCapabilityResource);
        }
    }
    Ok(lower)
}

/// Typed `net-error` result of the 1.3.0 `net-host` interface (NET-9).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum NetError {
    /// No declared resource permits the target or direction.
    Denied,
    /// Malformed host or port.
    InvalidTarget,
    /// DNS resolution failed or produced only forbidden addresses.
    Dns,
    /// Connection attempt failed.
    ConnectFailed,
    /// Stream is closed.
    Closed,
    /// Size exceeds the method or transfer limit.
    TooLarge,
    /// Other local network failure.
    Io,
}

impl NetError {
    /// Stable snake-case token matching the WIT spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::InvalidTarget => "invalid_target",
            Self::Dns => "dns",
            Self::ConnectFailed => "connect_failed",
            Self::Closed => "closed",
            Self::TooLarge => "too_large",
            Self::Io => "io",
        }
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for NetError {}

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
    requested == prefix
        || requested
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn relative_under_registered(prefix: &str, requested: &str) -> Option<String> {
    if prefix.is_empty() {
        return Some(requested.to_owned());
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
        NetRequired::Connect => true,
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

// Keep RELPATH_MAX_BYTES referenced in this module's bound checks.
const _: () = assert!(CAPABILITY_TARGET_MAX_BYTES >= RELPATH_MAX_BYTES);

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(
        capability: &str,
        level: ResourceLevel,
        target: &str,
        access: AccessMode,
    ) -> CapabilityResource {
        CapabilityResource::try_new(capability, level, target.to_owned(), access)
            .expect("valid resource")
    }

    #[test]
    fn fs_policy_matches_prefixes_levels_and_access_fail_closed() {
        let resources = vec![
            resource("fs", ResourceLevel::Project, "src", AccessMode::Read),
            resource("fs", ResourceLevel::Project, "out", AccessMode::Write),
            resource("fs", ResourceLevel::Global, "/data", AccessMode::Read),
        ];
        let auth = authorize_fs(&resources, true, "src/a.rs", AccessMode::Read).expect("read");
        assert_eq!(auth.level(), ResourceLevel::Project);
        assert_eq!(auth.target(), "src");
        assert_eq!(auth.relative().as_str(), "a.rs");
        assert_eq!(auth.access(), AccessMode::Read);
        assert_eq!(ResourceLevel::Project.as_str(), "project");
        assert_eq!(ResourceLevel::Global.as_str(), "global");
        let error = authorize_fs(&resources, true, "src2/a", AccessMode::Read);
        assert_eq!(error, Err(FsAuthError::Denied));
        let error = authorize_fs(&resources, true, "src/a", AccessMode::Write);
        assert_eq!(error, Err(FsAuthError::Denied));
        assert!(authorize_fs(&resources, true, "out/x", AccessMode::Write).is_ok());
        let root_policy = vec![resource(
            "fs",
            ResourceLevel::Project,
            "",
            AccessMode::ReadWrite,
        )];
        assert!(authorize_fs(&root_policy, true, "src2/a", AccessMode::Write).is_ok());
        let error = authorize_fs(&resources, false, "src/a", AccessMode::Read);
        assert_eq!(error, Err(FsAuthError::NoProject));
        let auth = authorize_fs(&resources, false, "/data/x", AccessMode::Read).expect("global");
        assert_eq!(auth.level(), ResourceLevel::Global);
        assert_eq!(auth.relative().as_str(), "x");
        let error = authorize_fs(&resources, true, "/data2/x", AccessMode::Read);
        assert_eq!(error, Err(FsAuthError::Denied));
        let error = authorize_fs(&resources, true, "../x", AccessMode::Read);
        assert_eq!(error, Err(FsAuthError::InvalidPath));
        let error = authorize_fs(&resources, true, "src//a", AccessMode::Read);
        assert_eq!(error, Err(FsAuthError::InvalidPath));
    }

    #[test]
    fn canonical_host_target_and_access_helpers_are_exact() {
        assert_eq!(
            canonicalize_net_host("Example.COM").expect("host"),
            "example.com"
        );
        assert_eq!(format_net_target("::1", 80), "[::1]:80");
        let ipv6 = parse_net_target("[::1]:80").expect("ipv6 target");
        assert!(ipv6.is_ip_literal());
        assert_eq!(ipv6.host(), "::1");
        assert_eq!(ipv6.port(), 80);
        assert_eq!(ipv6.canonical(), "[::1]:80");
        let name = NetTarget::try_new("example.com", 443).expect("name target");
        assert!(!name.is_ip_literal());
        assert_eq!(name.canonical(), "example.com:443");
        assert_eq!(validate_fs_target(ResourceLevel::Global, "/data"), Ok(()));
        assert!(validate_fs_target(ResourceLevel::Global, "/").is_err());
        for (mode, token) in [
            (AccessMode::Read, "read"),
            (AccessMode::Write, "write"),
            (AccessMode::ReadWrite, "read-write"),
        ] {
            assert_eq!(mode.as_str(), token, "case={token}");
            assert_eq!(AccessMode::parse(token), Some(mode), "case={token}");
        }
        assert!(AccessMode::ReadWrite.permits(AccessMode::Read));
        assert!(AccessMode::ReadWrite.permits(AccessMode::Write));
        assert!(!AccessMode::Read.permits(AccessMode::Write));
        assert!(AccessMode::Write.permits(AccessMode::Write));
    }

    #[test]
    fn net_policy_matches_canonical_host_port_and_access() {
        let resources = vec![
            resource(
                "net",
                ResourceLevel::Project,
                "example.com:443",
                AccessMode::Read,
            ),
            resource(
                "net",
                ResourceLevel::Global,
                "[::1]:80",
                AccessMode::ReadWrite,
            ),
        ];
        assert_eq!(
            authorize_net(&resources, false, "example.com", 443, NetRequired::Connect),
            Err(NetAuthError::NoProject)
        );
        let auth = authorize_net(&resources, true, "Example.COM", 443, NetRequired::Connect)
            .expect("project connect");
        assert_eq!(auth.level(), ResourceLevel::Project);
        assert_eq!(auth.target(), "example.com:443");
        assert_eq!(auth.access(), AccessMode::Read);
        assert_eq!(
            authorize_net(&resources, true, "example.com", 443, NetRequired::Write),
            Err(NetAuthError::Denied)
        );
        let auth =
            authorize_net(&resources, false, "::1", 80, NetRequired::Write).expect("global write");
        assert_eq!(auth.level(), ResourceLevel::Global);
        assert_eq!(
            authorize_net(&resources, false, "::1", 81, NetRequired::Read),
            Err(NetAuthError::Denied)
        );
        assert_eq!(
            authorize_net(&resources, true, "bad host!", 443, NetRequired::Connect),
            Err(NetAuthError::InvalidTarget)
        );
        for (error, token) in [
            (NetError::Denied, "denied"),
            (NetError::InvalidTarget, "invalid_target"),
            (NetError::Dns, "dns"),
            (NetError::ConnectFailed, "connect_failed"),
            (NetError::Closed, "closed"),
            (NetError::TooLarge, "too_large"),
            (NetError::Io, "io"),
        ] {
            assert_eq!(error.as_str(), token, "case={token}");
        }
    }
}
