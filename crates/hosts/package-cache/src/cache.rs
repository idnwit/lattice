//! The cache owner: verified install, verified read, and reopen.

use std::collections::BTreeSet;

use lattice_app_package::{MAX_PACKAGE_BYTES, Manifest, Package, PackageError, PackageId};

use crate::error::{CacheBound, CacheError};
use crate::index::{Admission, Index, Limits};
use crate::store::{PackageStore, StoreEntry};

/// One cached package as the index knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedPackage {
    manifest: Manifest,
    len: usize,
}

impl CachedPackage {
    pub(crate) fn new(manifest: Manifest, len: usize) -> Self {
        Self { manifest, len }
    }

    /// The verified manifest of the cached package.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The canonical package byte length.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the canonical bytes are empty; never true for a valid package.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Outcome of a successful [`PackageCache::install`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    /// The package entered the cache.
    New,
    /// The package was already cached; nothing changed.
    AlreadyCached,
}

/// Why [`PackageCache::open`] discarded one stored item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardReason {
    /// The item name is not a package identifier.
    Foreign,
    /// The store failed to read the item.
    Unreadable,
    /// The bytes fail verification for the identifier they are named by.
    Invalid(PackageError),
    /// An earlier item holds the application id with another mode (PP-6).
    ModeChange,
    /// Keeping the item would exceed a cache bound (PP-41).
    Full(CacheBound),
}

/// One stored item that [`PackageCache::open`] removed instead of indexing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discarded {
    entry: StoreEntry,
    reason: DiscardReason,
}

impl Discarded {
    /// The removed item.
    pub fn entry(&self) -> &StoreEntry {
        &self.entry
    }

    /// Why it was removed.
    pub fn reason(&self) -> DiscardReason {
        self.reason
    }
}

/// The worker package cache: one store and the index of its verified
/// packages.
///
/// One owner drives it through `&mut self`; it holds no lock.
#[derive(Debug)]
pub struct PackageCache<S> {
    store: S,
    index: Index,
}

impl<S: PackageStore> PackageCache<S> {
    /// Opens a cache over `store` and rebuilds the index from it (PP-9).
    ///
    /// Every stored item is re-verified. Items that fail are removed from
    /// the store and returned, so the cache holds only valid packages.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the store cannot list its items.
    pub fn open(store: S) -> Result<(Self, Vec<Discarded>), CacheError> {
        Self::open_with_limits(store, Limits::SPEC)
    }

    pub(crate) fn open_with_limits(
        mut store: S,
        limits: Limits,
    ) -> Result<(Self, Vec<Discarded>), CacheError> {
        let entries = store.list().map_err(CacheError::Storage)?;
        let mut cache = Self {
            store,
            index: Index::new(limits),
        };
        let mut discarded = Vec::new();
        for entry in entries {
            if let Err(reason) = cache.restore(&entry) {
                // A failed removal leaves the item outside the index; the
                // next write of that name replaces it, and the next open
                // retries the removal.
                let _ignored = cache.store.remove(&entry);
                discarded.push(Discarded { entry, reason });
            }
        }
        Ok((cache, discarded))
    }

    /// Re-verifies one stored item and indexes it.
    fn restore(&mut self, entry: &StoreEntry) -> Result<(), DiscardReason> {
        let StoreEntry::Package(id) = entry else {
            return Err(DiscardReason::Foreign);
        };
        let bytes = self
            .store
            .read(id, MAX_PACKAGE_BYTES)
            .map_err(|_| DiscardReason::Unreadable)?;
        let package = Package::decode_verified(&bytes, id).map_err(DiscardReason::Invalid)?;
        match self.index.admit(id, package.manifest(), bytes.len()) {
            Ok(_) => {
                self.index
                    .commit(*id, package.manifest().clone(), bytes.len());
                Ok(())
            }
            Err(CacheError::Full(bound)) => Err(DiscardReason::Full(bound)),
            // `admit` refuses only with `Full` or `ModeChange`.
            Err(_) => Err(DiscardReason::ModeChange),
        }
    }

    /// Verifies and durably installs package bytes received for `id`.
    ///
    /// Checks run in order: PP-14 hash and PP-37 canonical form with the
    /// manifest checks, then PP-6, then the PP-41 bounds. Bytes reach the
    /// store only after every check passes. Installing a cached package
    /// again changes nothing.
    ///
    /// # Errors
    ///
    /// [`CacheError::Invalid`], [`CacheError::ModeChange`],
    /// [`CacheError::Full`], or [`CacheError::Storage`]; the cache is then
    /// unchanged.
    pub fn install(&mut self, id: &PackageId, bytes: &[u8]) -> Result<Installed, CacheError> {
        let package = Package::decode_verified(bytes, id)?;
        if self.index.admit(id, package.manifest(), bytes.len())? == Admission::Cached {
            return Ok(Installed::AlreadyCached);
        }
        self.store.write(id, bytes).map_err(CacheError::Storage)?;
        self.index
            .commit(*id, package.manifest().clone(), bytes.len());
        Ok(Installed::New)
    }

    /// Reads the canonical bytes of a cached package, re-checking their hash
    /// (PKR-11).
    ///
    /// Returns `None` for a package not in the cache.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the store fails, or
    /// [`CacheError::Invalid`] when the bytes no longer hash to `id`. Either
    /// way the package leaves the cache and becomes unavailable (PP-10).
    pub fn read(&mut self, id: &PackageId) -> Result<Option<Vec<u8>>, CacheError> {
        if self.index.get(id).is_none() {
            return Ok(None);
        }
        let checked = match self.store.read(id, MAX_PACKAGE_BYTES) {
            Ok(bytes) if PackageId::of_bytes(&bytes) == *id => return Ok(Some(bytes)),
            Ok(_) => CacheError::Invalid(PackageError::HashMismatch),
            Err(error) => CacheError::Storage(error),
        };
        self.index.forget(id);
        // The package already left the index; a failed removal leaves a
        // file that the next open re-verifies and discards.
        let _ignored = self.store.remove(&StoreEntry::Package(*id));
        Err(checked)
    }

    /// The distinct inventory identifiers not cached yet, to request through
    /// `pkg.get` (PP-13).
    ///
    /// # Errors
    ///
    /// [`CacheError::Full`] with [`CacheBound::Packages`] when caching all
    /// of them would exceed `PKG_MAX_CACHED_PACKAGES` (PKR-9 `cache_full`).
    pub fn missing(&self, inventory: &[PackageId]) -> Result<BTreeSet<PackageId>, CacheError> {
        self.index.missing(inventory)
    }

    /// The cached package of `id`.
    pub fn get(&self, id: &PackageId) -> Option<&CachedPackage> {
        self.index.get(id)
    }

    /// Every cached package, in identifier order.
    pub fn iter(&self) -> impl Iterator<Item = (&PackageId, &CachedPackage)> {
        self.index.iter()
    }

    /// The number of cached packages.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Whether the cache holds no package.
    pub fn is_empty(&self) -> bool {
        self.index.len() == 0
    }

    /// The total canonical bytes of cached packages.
    pub fn bytes(&self) -> usize {
        self.index.bytes()
    }

    /// Closes the cache and returns its store.
    pub fn into_store(self) -> S {
        self.store
    }
}
