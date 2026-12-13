# lattice-package-cache

The worker package cache of `docs/specs/app_sdk/12-package-provisioning.md`:
durable, content-addressed storage of verified canonical package bytes.
It implements the worker-cache rules PP-8 through PP-10, the install
check of PP-14 and PP-37, the cross-package mode check PP-6, and the
bounds PP-38 through PP-42. It owns no RPC, no desired inventory, and no
version selection: the `pkg` services and the reconciler drive it.

## Shape

- [`PackageCache`] is the owner. It pairs one [`PackageStore`] with an
  in-memory index of identifier, canonical byte length, and verified
  manifest. The index is the sans-IO core: it decides admission and holds
  no I/O, clock, or randomness.
- [`PackageCache::install`] runs, in order: `Package::decode_verified`
  (PP-14 hash, PP-37 canonical form, MF checks), the PP-6 mode check, then
  the `PKG_MAX_CACHED_PACKAGES` and `PKG_MAX_CACHE_BYTES` bounds (PP-41).
  Bytes reach the store only after every check passes, and the index
  changes only after the store write succeeds. A refusal evicts nothing
  (PP-38). Installing a cached package again answers
  [`Installed::AlreadyCached`].
- [`PackageCache::open`] rebuilds the index from the store (PP-9). It
  re-verifies every item in name order and returns each item it does not
  index as a [`Discarded`]. It removes only leftover temporary files and
  package files that fail verification (PP-56); foreign, unreadable,
  mode-conflicting, and over-bound items stay stored (PP-38, PP-57).
- [`PackageCache::read`] returns cached bytes for `pkg.get` after
  re-checking their hash (PKR-11). Bytes that fail are removed; a read
  error only drops the package from the index (PP-57).
- [`PackageCache::missing`] answers PP-13: the inventory identifiers not
  cached yet, or [`CacheBound::Packages`] when caching them all would
  exceed the packages bound (PKR-9 `cache_full`).
- [`PackageStore`] is the byte-storage port. [`FsStore`] is the
  filesystem leaf; [`MemoryStore`] keeps bytes in memory for tests.

Every [`CacheError`] has a stable [`code`](CacheError::code).

## On-disk layout

```text
<cache directory>/
├─ .lattice-package-cache               marker: "lattice-package-cache 1\n", locked
├─ .lattice-package-cache.tmp           marker being created, removed on open
├─ <64 lowercase hex package id>        canonical package bytes
└─ .<id>.tmp.<pid>.<n>                  in-flight write, removed on open
```

[`FsStore::open`] marks a missing or empty directory and refuses any
other unmarked one (PP-54), so a misconfigured path is never touched. It
holds an exclusive lock on the marker until it drops; a second opener
gets [`CacheError::Locked`] (PP-55). Only regular files with UTF-8 names
can be the cache's; symlinks, directories, and other names are foreign.
A write creates the temporary file exclusively, writes and fsyncs it,
renames it over the final name, then fsyncs the directory.

## Ownership

One owner task drives a cache through `&mut self`. Nothing is shared in
memory and nothing locks in-process (`.rules/architecture.md` ›
Ownership: no locks); other tasks reach the cache by message. The marker
file lock is inter-process exclusion, which that rule allows.

## Usage

```rust
use lattice_app_package::{InstanceMode, Manifest, Package, PackageId, Runner};
use lattice_package_cache::{FsStore, Installed, PackageCache};

let manifest = Manifest::try_new(
    "dev.lattice.example".to_owned(),
    "0.1.0",
    "lattice:app@1.0.0",
    InstanceMode::Pane,
    Runner::Wasm,
    Vec::new(),
)?;
let bytes = Package::try_new(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())?.encode();
let id = PackageId::of_bytes(&bytes);

let directory = std::env::temp_dir().join(format!("lattice-cache-doc-{}", std::process::id()));
let (mut cache, discarded) = PackageCache::open(FsStore::open(&directory)?)?;
assert!(discarded.is_empty());
assert_eq!(cache.missing(&[id])?.len(), 1);
assert_eq!(cache.install(&id, &bytes)?, Installed::New);
drop(cache);

let (mut cache, _) = PackageCache::open(FsStore::open(&directory)?)?;
assert_eq!(cache.read(&id)?, Some(bytes));
std::fs::remove_dir_all(&directory)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```
