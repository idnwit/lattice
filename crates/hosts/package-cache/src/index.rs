//! The sans-IO cache index: admission rules of PP-6, PP-13, and PP-41.

use std::collections::{BTreeMap, BTreeSet};

use lattice_app_package::{Manifest, PKG_MAX_CACHE_BYTES, PKG_MAX_CACHED_PACKAGES, PackageId};

use crate::cache::CachedPackage;
use crate::error::{CacheBound, CacheError};

/// The PP-41 bounds one index enforces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) packages: usize,
    pub(crate) bytes: usize,
}

impl Limits {
    /// The spec bounds `PKG_MAX_CACHED_PACKAGES` and `PKG_MAX_CACHE_BYTES`.
    pub(crate) const SPEC: Self = Self {
        packages: PKG_MAX_CACHED_PACKAGES,
        bytes: PKG_MAX_CACHE_BYTES,
    };
}

/// Whether an admitted package is new or already cached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    New,
    Cached,
}

/// In-memory index of cached packages: identifier, byte length, manifest.
///
/// Pure state: no I/O, no clock. Every entry passed [`Index::admit`], so
/// the index never exceeds its limits and holds one instance mode per
/// application id.
#[derive(Debug)]
pub(crate) struct Index {
    limits: Limits,
    entries: BTreeMap<PackageId, CachedPackage>,
    bytes: usize,
}

impl Index {
    pub(crate) fn new(limits: Limits) -> Self {
        Self {
            limits,
            entries: BTreeMap::new(),
            bytes: 0,
        }
    }

    /// Decides whether a verified package of `len` canonical bytes may
    /// enter the index, without changing it.
    ///
    /// # Errors
    ///
    /// [`CacheError::ModeChange`] for PP-6, then [`CacheError::Full`] for
    /// PP-41, packages bound first.
    pub(crate) fn admit(
        &self,
        id: &PackageId,
        manifest: &Manifest,
        len: usize,
    ) -> Result<Admission, CacheError> {
        if self.entries.contains_key(id) {
            return Ok(Admission::Cached);
        }
        let mode_changes = self.entries.values().any(|cached| {
            cached.manifest().id() == manifest.id()
                && cached.manifest().instance_mode() != manifest.instance_mode()
        });
        if mode_changes {
            return Err(CacheError::ModeChange);
        }
        if self.entries.len() >= self.limits.packages {
            return Err(CacheError::Full(CacheBound::Packages));
        }
        if len > self.limits.bytes.saturating_sub(self.bytes) {
            return Err(CacheError::Full(CacheBound::Bytes));
        }
        Ok(Admission::New)
    }

    /// Records a package that [`Index::admit`] answered [`Admission::New`]
    /// for and whose bytes are stored.
    pub(crate) fn commit(&mut self, id: PackageId, manifest: Manifest, len: usize) {
        if self
            .entries
            .insert(id, CachedPackage::new(manifest, len))
            .is_none()
        {
            self.bytes = self.bytes.saturating_add(len);
        }
    }

    /// Drops one entry, for bytes found corrupt after admission.
    pub(crate) fn forget(&mut self, id: &PackageId) {
        if let Some(cached) = self.entries.remove(id) {
            self.bytes = self.bytes.saturating_sub(cached.len());
        }
    }

    pub(crate) fn get(&self, id: &PackageId) -> Option<&CachedPackage> {
        self.entries.get(id)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&PackageId, &CachedPackage)> {
        self.entries.iter()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// The distinct inventory identifiers not cached yet (PP-13).
    ///
    /// # Errors
    ///
    /// [`CacheError::Full`] with [`CacheBound::Packages`] when caching all
    /// of them would exceed the packages bound (PKR-9 `cache_full`).
    pub(crate) fn missing(
        &self,
        inventory: &[PackageId],
    ) -> Result<BTreeSet<PackageId>, CacheError> {
        let missing: BTreeSet<PackageId> = inventory
            .iter()
            .filter(|id| !self.entries.contains_key(id))
            .copied()
            .collect();
        if missing.len() > self.limits.packages.saturating_sub(self.entries.len()) {
            return Err(CacheError::Full(CacheBound::Packages));
        }
        Ok(missing)
    }
}
