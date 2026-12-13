//! Cache refusals and storage failures.

use std::fmt;
use std::io;

use lattice_app_package::PackageError;
use thiserror::Error;

/// The PP-41 bound an install or inventory would exceed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheBound {
    /// `PKG_MAX_CACHED_PACKAGES`.
    Packages,
    /// `PKG_MAX_CACHE_BYTES`.
    Bytes,
}

impl fmt::Display for CacheBound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Packages => "PKG_MAX_CACHED_PACKAGES",
            Self::Bytes => "PKG_MAX_CACHE_BYTES",
        })
    }
}

/// Failure of a cache operation.
///
/// Every refusal leaves the index and the store unchanged, so the package
/// stays unavailable per PP-10 and PP-42. Variants never carry package
/// bytes.
#[derive(Debug, Error)]
pub enum CacheError {
    /// The bytes fail PP-14, PP-37, or a manifest check of MF-17.
    #[error(transparent)]
    Invalid(#[from] PackageError),
    /// The application id is cached with another instance mode (PP-6).
    #[error("application id is cached with another instance mode")]
    ModeChange,
    /// The install would exceed a cache bound (PP-41); nothing is evicted
    /// (PP-38).
    #[error("package cache full: {0}")]
    Full(CacheBound),
    /// The package store failed to list, read, write, or remove.
    #[error("package storage failed")]
    Storage(#[source] io::Error),
    /// The directory is neither empty nor marked as a cache (PP-52).
    #[error("directory is not a package cache")]
    NotCacheDirectory,
    /// The cache marker names an unknown format version (PP-52).
    #[error("unsupported package cache format")]
    UnsupportedFormat,
    /// Another process owns the cache directory (PP-53).
    #[error("package cache is locked by another process")]
    Locked,
}

impl CacheError {
    /// Stable machine-readable code of this failure.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid(error) => error.code(),
            Self::ModeChange => "package_cache.mode_change",
            Self::Full(CacheBound::Packages) => "package_cache.full_packages",
            Self::Full(CacheBound::Bytes) => "package_cache.full_bytes",
            Self::Storage(_) => "package_cache.storage",
            Self::NotCacheDirectory => "package_cache.not_cache_directory",
            Self::UnsupportedFormat => "package_cache.unsupported_format",
            Self::Locked => "package_cache.locked",
        }
    }
}
