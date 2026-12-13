//! The byte-storage port of the cache and its in-memory implementation.

use std::collections::BTreeMap;
use std::io;

use lattice_app_package::PackageId;

/// One stored item, named either by a package identifier or by anything
/// else.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StoreEntry {
    /// An item whose name is exactly the text form of a package identifier.
    Package(PackageId),
    /// A temporary file this store left behind, such as after a crash.
    Temp(String),
    /// Any other item: not written by the cache and never removed (PP-54).
    Foreign(String),
}

/// Durable byte storage for canonical package bytes, keyed by package
/// identifier.
///
/// The store never interprets bytes: the cache verifies them. Every method
/// takes `&mut self` because one owner drives one store.
pub trait PackageStore {
    /// Lists every stored item.
    ///
    /// # Errors
    ///
    /// The underlying storage failure.
    fn list(&mut self) -> io::Result<Vec<StoreEntry>>;

    /// Reads the bytes stored for `id`, at most `limit` bytes.
    ///
    /// A store may return more than `limit` bytes only up to `limit + 1`,
    /// so the caller can detect an oversized item.
    ///
    /// # Errors
    ///
    /// The underlying storage failure, including a missing item.
    fn read(&mut self, id: &PackageId, limit: usize) -> io::Result<Vec<u8>>;

    /// Stores `bytes` for `id` atomically and durably, replacing any item of
    /// that name.
    ///
    /// After an error, the item of that name is either absent, its old
    /// content, or exactly `bytes`; never a partial write.
    ///
    /// # Errors
    ///
    /// The underlying storage failure.
    fn write(&mut self, id: &PackageId, bytes: &[u8]) -> io::Result<()>;

    /// Removes one stored item.
    ///
    /// # Errors
    ///
    /// The underlying storage failure.
    fn remove(&mut self, entry: &StoreEntry) -> io::Result<()>;
}

/// A [`PackageStore`] held in memory, for tests and in-process hosts.
///
/// It survives a cache reopen through [`crate::PackageCache::into_store`],
/// never a process restart.
#[derive(Clone, Debug, Default)]
pub struct MemoryStore {
    items: BTreeMap<StoreEntry, Vec<u8>>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl PackageStore for MemoryStore {
    fn list(&mut self) -> io::Result<Vec<StoreEntry>> {
        Ok(self.items.keys().cloned().collect())
    }

    fn read(&mut self, id: &PackageId, limit: usize) -> io::Result<Vec<u8>> {
        let bytes = self
            .items
            .get(&StoreEntry::Package(*id))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        Ok(bytes
            .iter()
            .take(limit.saturating_add(1))
            .copied()
            .collect())
    }

    fn write(&mut self, id: &PackageId, bytes: &[u8]) -> io::Result<()> {
        self.items.insert(StoreEntry::Package(*id), bytes.to_vec());
        Ok(())
    }

    fn remove(&mut self, entry: &StoreEntry) -> io::Result<()> {
        self.items.remove(entry);
        Ok(())
    }
}
