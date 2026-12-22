//! Canonical filesystem and network target parsing.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use crate::bounds::{CAPABILITY_TARGET_MAX_BYTES, NET_HOST_MAX_BYTES};
use crate::error::WasmRuntimeError;
use crate::fs::validate_rel_path;

use super::ResourceLevel;

pub(super) fn is_canonical_absolute_path(path: &str) -> bool {
    if !path.starts_with('/') || path.len() > CAPABILITY_TARGET_MAX_BYTES || path.contains('\0') {
        return false;
    }
    if path == "/" {
        return true;
    }
    if path.ends_with('/') {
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
        ResourceLevel::Project => canonicalize_project_fs_target(target),
        ResourceLevel::Global => canonicalize_global_fs_target(target),
    }
}

fn canonicalize_project_fs_target(target: &str) -> Result<String, WasmRuntimeError> {
    if target.is_empty() || target == "/" {
        return Ok(String::new());
    }
    let trimmed = target.strip_prefix('/').unwrap_or(target);
    let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
    validate_rel_path(trimmed).map_err(|_| WasmRuntimeError::InvalidCapabilityResource)?;
    if trimmed.is_empty() && !target.is_empty() && target != "/" {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    Ok(trimmed.to_owned())
}

fn canonicalize_global_fs_target(target: &str) -> Result<String, WasmRuntimeError> {
    if !target.starts_with('/') {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    if target == "/" {
        return Ok("/".to_owned());
    }
    let trimmed = target.strip_suffix('/').unwrap_or(target);
    if trimmed.is_empty() || trimmed == "/" {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    if !is_canonical_absolute_path(trimmed) {
        return Err(WasmRuntimeError::InvalidCapabilityResource);
    }
    Ok(trimmed.to_owned())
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
        if std::net::Ipv6Addr::from_str(host).is_err() {
            return Err(WasmRuntimeError::InvalidCapabilityResource);
        }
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
    if let Some(inner) = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        let ip = std::net::Ipv6Addr::from_str(inner)
            .map_err(|_| WasmRuntimeError::InvalidCapabilityResource)?;
        return Ok(IpAddr::V6(ip).to_string());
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
