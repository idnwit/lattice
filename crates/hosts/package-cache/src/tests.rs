use std::io;

use lattice_app_package::{InstanceMode, Manifest, Package, PackageError, PackageId, Runner};

use crate::cache::{DiscardReason, Installed, PackageCache};
use crate::error::{CacheBound, CacheError};
use crate::index::Limits;
use crate::store::{MemoryStore, PackageStore, StoreEntry};

fn package(app: &str, version: &str, mode: InstanceMode) -> (PackageId, Vec<u8>) {
    let manifest = Manifest::try_new(
        app.to_owned(),
        version,
        "lattice:app@1.0.0",
        mode,
        Runner::Wasm,
        Vec::new(),
    )
    .expect("valid manifest");
    let package = Package::try_new(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())
        .expect("valid package");
    let bytes = package.encode();
    (PackageId::of_bytes(&bytes), bytes)
}

fn pane(app: &str, version: &str) -> (PackageId, Vec<u8>) {
    package(app, version, InstanceMode::Pane)
}

fn open(store: MemoryStore) -> PackageCache<MemoryStore> {
    let (cache, discarded) = PackageCache::open(store).expect("open");
    assert!(discarded.is_empty(), "unexpected discards: {discarded:?}");
    cache
}

fn open_limited(store: MemoryStore, packages: usize, bytes: usize) -> PackageCache<MemoryStore> {
    PackageCache::open_with_limits(store, Limits { packages, bytes })
        .expect("open")
        .0
}

fn stored(cache: PackageCache<MemoryStore>) -> Vec<StoreEntry> {
    cache.into_store().list().expect("list")
}

#[test]
fn cache_survives_reopen() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (b, b_bytes) = package("dev.lattice.b", "2.0.0", InstanceMode::Worker);
    let mut cache = open(MemoryStore::new());
    cache.install(&a, &a_bytes).expect("install a");
    cache.install(&b, &b_bytes).expect("install b");

    let mut reopened = open(cache.into_store());
    let ids: Vec<PackageId> = reopened.iter().map(|(id, _)| *id).collect();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(ids, want);
    assert_eq!(reopened.bytes(), a_bytes.len() + b_bytes.len());
    assert_eq!(
        reopened.get(&b).map(|cached| cached.manifest().id()),
        Some("dev.lattice.b")
    );
    assert_eq!(reopened.read(&a).expect("read"), Some(a_bytes));
}

#[test]
fn bad_hash_refused() {
    let (a, _) = pane("dev.lattice.a", "1.0.0");
    let (_, b_bytes) = pane("dev.lattice.b", "1.0.0");
    let mut cache = open(MemoryStore::new());
    let refused = cache.install(&a, &b_bytes);
    assert!(
        matches!(
            refused,
            Err(CacheError::Invalid(PackageError::HashMismatch))
        ),
        "{refused:?}"
    );
    assert!(cache.is_empty());
    assert!(stored(cache).is_empty());
}

#[test]
fn non_canonical_bytes_refused_even_when_the_hash_matches() {
    let (_, mut bytes) = pane("dev.lattice.a", "1.0.0");
    bytes.push(0);
    let id = PackageId::of_bytes(&bytes);
    let mut cache = open(MemoryStore::new());
    let refused = cache.install(&id, &bytes);
    assert!(
        matches!(
            refused,
            Err(CacheError::Invalid(PackageError::NonCanonical))
        ),
        "{refused:?}"
    );
    assert!(stored(cache).is_empty());
}

#[test]
fn install_is_idempotent() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let mut cache = open(MemoryStore::new());
    assert_eq!(cache.install(&a, &a_bytes).expect("first"), Installed::New);
    assert_eq!(
        cache.install(&a, &a_bytes).expect("second"),
        Installed::AlreadyCached
    );
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.bytes(), a_bytes.len());
}

#[test]
fn mode_change_refused() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (a2, a2_bytes) = package("dev.lattice.a", "2.0.0", InstanceMode::Worker);
    let (a3, a3_bytes) = pane("dev.lattice.a", "3.0.0");
    let mut cache = open(MemoryStore::new());
    cache.install(&a, &a_bytes).expect("install a");
    let refused = cache.install(&a2, &a2_bytes);
    assert!(
        matches!(refused, Err(CacheError::ModeChange)),
        "{refused:?}"
    );
    assert_eq!(
        cache.install(&a3, &a3_bytes).expect("same mode"),
        Installed::New
    );
    assert!(cache.get(&a2).is_none());
}

#[test]
fn packages_bound_refused_without_eviction() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (b, b_bytes) = pane("dev.lattice.b", "1.0.0");
    let (c, c_bytes) = pane("dev.lattice.c", "1.0.0");
    let mut cache = open_limited(MemoryStore::new(), 2, usize::MAX);
    cache.install(&a, &a_bytes).expect("a");
    cache.install(&b, &b_bytes).expect("b");
    let refused = cache.install(&c, &c_bytes);
    assert!(
        matches!(refused, Err(CacheError::Full(CacheBound::Packages))),
        "{refused:?}"
    );
    assert!(cache.get(&a).is_some() && cache.get(&b).is_some());
    assert_eq!(
        cache.install(&a, &a_bytes).expect("cached"),
        Installed::AlreadyCached
    );
    let mut want = vec![StoreEntry::Package(a), StoreEntry::Package(b)];
    want.sort();
    assert_eq!(stored(cache), want);
}

#[test]
fn bytes_bound_refused_without_eviction() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (b, b_bytes) = pane("dev.lattice.b", "1.0.0");
    let (c, c_bytes) = pane("dev.lattice.cc", "1.0.0");
    let limit = a_bytes.len() + b_bytes.len();
    let mut cache = open_limited(MemoryStore::new(), usize::MAX, limit);
    cache.install(&a, &a_bytes).expect("a");
    cache
        .install(&b, &b_bytes)
        .expect("b fills the bound exactly");
    let refused = cache.install(&c, &c_bytes);
    assert!(
        matches!(refused, Err(CacheError::Full(CacheBound::Bytes))),
        "{refused:?}"
    );
    assert_eq!(cache.bytes(), limit);
    assert_eq!(cache.len(), 2);
    assert_eq!(stored(cache).len(), 2);
}

#[test]
fn corrupt_file_on_disk_discarded_on_open() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (b, b_bytes) = pane("dev.lattice.b", "1.0.0");
    let mut store = MemoryStore::new();
    store.write(&a, &a_bytes).expect("write a");
    let mut tampered = b_bytes;
    if let Some(last) = tampered.last_mut() {
        *last ^= 1;
    }
    store.write(&b, &tampered).expect("write b");

    let (cache, discarded) = PackageCache::open(store).expect("open");
    let reasons: Vec<(StoreEntry, DiscardReason)> = discarded
        .iter()
        .map(|item| (item.entry().clone(), item.reason()))
        .collect();
    assert_eq!(
        reasons,
        vec![(
            StoreEntry::Package(b),
            DiscardReason::Invalid(PackageError::HashMismatch)
        )]
    );
    assert_eq!(cache.iter().map(|(id, _)| *id).collect::<Vec<_>>(), vec![a]);
    assert_eq!(stored(cache), vec![StoreEntry::Package(a)]);
}

#[test]
fn open_discards_mode_conflicts_and_over_bound_items() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (a2, a2_bytes) = package("dev.lattice.a", "2.0.0", InstanceMode::Worker);
    let (b, b_bytes) = pane("dev.lattice.b", "1.0.0");
    let (c, c_bytes) = pane("dev.lattice.c", "1.0.0");
    let mut store = MemoryStore::new();
    for (id, bytes) in [(a, &a_bytes), (a2, &a2_bytes), (b, &b_bytes), (c, &c_bytes)] {
        store.write(&id, bytes).expect("write");
    }
    let (cache, discarded) = PackageCache::open_with_limits(
        store,
        Limits {
            packages: 2,
            bytes: usize::MAX,
        },
    )
    .expect("open");
    assert_eq!(cache.len(), 2);
    assert_eq!(discarded.len(), 2);
    assert!(
        discarded.iter().all(|item| !item.reason().removes()),
        "PP-38: open evicts no valid package"
    );
    let kept: Vec<PackageId> = cache.iter().map(|(id, _)| *id).collect();
    assert!(
        !(kept.contains(&a) && kept.contains(&a2)),
        "PP-6 holds after open"
    );
    assert_eq!(stored(cache).len(), 4, "PP-38: every valid file stays");
}

/// A store whose reads turn corrupt after `honest_reads` reads, as when
/// the disk changes while the cache is open.
struct CorruptAfter {
    inner: MemoryStore,
    honest_reads: usize,
}

impl PackageStore for CorruptAfter {
    fn list(&mut self) -> io::Result<Vec<StoreEntry>> {
        self.inner.list()
    }
    fn read(&mut self, id: &PackageId, limit: usize) -> io::Result<Vec<u8>> {
        let mut bytes = self.inner.read(id, limit)?;
        match self.honest_reads.checked_sub(1) {
            Some(left) => self.honest_reads = left,
            None => bytes.truncate(4),
        }
        Ok(bytes)
    }
    fn write(&mut self, id: &PackageId, bytes: &[u8]) -> io::Result<()> {
        self.inner.write(id, bytes)
    }
    fn remove(&mut self, entry: &StoreEntry) -> io::Result<()> {
        self.inner.remove(entry)
    }
}

#[test]
fn read_of_corrupted_bytes_forgets_the_package() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let mut inner = MemoryStore::new();
    inner.write(&a, &a_bytes).expect("write");
    let store = CorruptAfter {
        inner,
        honest_reads: 1,
    };
    let (mut cache, discarded) = PackageCache::open(store).expect("open");
    assert!(discarded.is_empty() && cache.get(&a).is_some());
    let refused = cache.read(&a);
    assert!(
        matches!(
            refused,
            Err(CacheError::Invalid(PackageError::HashMismatch))
        ),
        "{refused:?}"
    );
    assert!(cache.get(&a).is_none());
    assert_eq!(cache.read(&a).expect("absent"), None);
    assert!(cache.into_store().inner.list().expect("list").is_empty());
}

#[test]
fn missing_lists_only_uncached_inventory_entries() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (b, _) = pane("dev.lattice.b", "1.0.0");
    let mut cache = open(MemoryStore::new());
    cache.install(&a, &a_bytes).expect("install");
    let missing = cache.missing(&[a, b, b]).expect("fits");
    assert_eq!(missing.into_iter().collect::<Vec<_>>(), vec![b]);
}

#[test]
fn missing_refuses_an_inventory_over_the_packages_bound() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (b, _) = pane("dev.lattice.b", "1.0.0");
    let (c, _) = pane("dev.lattice.c", "1.0.0");
    let mut cache = open_limited(MemoryStore::new(), 2, usize::MAX);
    cache.install(&a, &a_bytes).expect("install");
    assert!(cache.missing(&[a, b]).is_ok());
    let refused = cache.missing(&[a, b, c]);
    assert!(
        matches!(refused, Err(CacheError::Full(CacheBound::Packages))),
        "{refused:?}"
    );
}

/// A store whose writes always fail.
#[derive(Default)]
struct FailingWrites(MemoryStore);

impl PackageStore for FailingWrites {
    fn list(&mut self) -> io::Result<Vec<StoreEntry>> {
        self.0.list()
    }
    fn read(&mut self, id: &PackageId, limit: usize) -> io::Result<Vec<u8>> {
        self.0.read(id, limit)
    }
    fn write(&mut self, _: &PackageId, _: &[u8]) -> io::Result<()> {
        Err(io::Error::other("disk full"))
    }
    fn remove(&mut self, entry: &StoreEntry) -> io::Result<()> {
        self.0.remove(entry)
    }
}

#[test]
fn storage_failure_leaves_the_index_unchanged() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let (mut cache, _) = PackageCache::open(FailingWrites::default()).expect("open");
    let refused = cache.install(&a, &a_bytes);
    assert!(
        matches!(refused, Err(CacheError::Storage(_))),
        "{refused:?}"
    );
    assert_eq!(
        refused.map_err(|error| error.code()).err(),
        Some("package_cache.storage")
    );
    assert!(cache.is_empty());
    assert_eq!(cache.bytes(), 0);
}

/// A store whose reads fail with a transient I/O error while
/// `failing_reads` is nonzero, counting down.
struct FlakyReads {
    inner: MemoryStore,
    honest_reads: usize,
    failing_reads: usize,
}

impl PackageStore for FlakyReads {
    fn list(&mut self) -> io::Result<Vec<StoreEntry>> {
        self.inner.list()
    }
    fn read(&mut self, id: &PackageId, limit: usize) -> io::Result<Vec<u8>> {
        if let Some(left) = self.honest_reads.checked_sub(1) {
            self.honest_reads = left;
            return self.inner.read(id, limit);
        }
        if let Some(left) = self.failing_reads.checked_sub(1) {
            self.failing_reads = left;
            return Err(io::Error::other("transient"));
        }
        self.inner.read(id, limit)
    }
    fn write(&mut self, id: &PackageId, bytes: &[u8]) -> io::Result<()> {
        self.inner.write(id, bytes)
    }
    fn remove(&mut self, entry: &StoreEntry) -> io::Result<()> {
        self.inner.remove(entry)
    }
}

#[test]
fn unreadable_item_on_open_stays_stored_and_unavailable() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let mut inner = MemoryStore::new();
    inner.write(&a, &a_bytes).expect("write");
    let store = FlakyReads {
        inner,
        honest_reads: 0,
        failing_reads: 1,
    };
    let (cache, discarded) = PackageCache::open(store).expect("open");
    assert_eq!(discarded.len(), 1);
    assert_eq!(discarded[0].reason(), DiscardReason::Unreadable);
    assert!(cache.get(&a).is_none(), "PP-57: unavailable");

    let (reopened, discarded) = PackageCache::open(cache.into_store()).expect("reopen");
    assert!(discarded.is_empty());
    assert!(reopened.get(&a).is_some(), "PP-57: the file stayed on disk");
}

#[test]
fn transient_read_error_keeps_the_stored_bytes() {
    let (a, a_bytes) = pane("dev.lattice.a", "1.0.0");
    let mut inner = MemoryStore::new();
    inner.write(&a, &a_bytes).expect("write");
    let store = FlakyReads {
        inner,
        honest_reads: 1,
        failing_reads: 1,
    };
    let (mut cache, _) = PackageCache::open(store).expect("open");
    let refused = cache.read(&a);
    assert!(
        matches!(refused, Err(CacheError::Storage(_))),
        "{refused:?}"
    );
    assert!(cache.get(&a).is_none(), "PP-57: unavailable");
    let (mut reopened, _) = PackageCache::open(cache.into_store()).expect("reopen");
    assert_eq!(reopened.read(&a).expect("read"), Some(a_bytes));
}
