//! The cache over [`FsStore`]: durability across reopen (PP-9) and
//! discarding of corrupt or foreign files.
#![expect(clippy::expect_used, reason = "test setup failures are test failures")]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use lattice_app_package::{InstanceMode, Manifest, Package, PackageError, PackageId, Runner};
use lattice_package_cache::{CacheError, DiscardReason, FsStore, PackageCache, StoreEntry};

fn pane(app: &str) -> (PackageId, Vec<u8>) {
    let manifest = Manifest::try_new(
        app.to_owned(),
        "1.0.0",
        "lattice:app@1.0.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
    )
    .expect("valid manifest");
    let bytes = Package::try_new(manifest, Some(b"runner".to_vec()), b"viewer".to_vec())
        .expect("valid package")
        .encode();
    (PackageId::of_bytes(&bytes), bytes)
}

fn names(directory: &Path) -> BTreeSet<String> {
    fs::read_dir(directory)
        .expect("read dir")
        .map(|item| {
            item.expect("item")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn open(directory: &Path) -> PackageCache<FsStore> {
    let (cache, discarded) =
        PackageCache::open(FsStore::open(directory).expect("store")).expect("open");
    assert!(discarded.is_empty(), "unexpected discards: {discarded:?}");
    cache
}

#[test]
fn cache_survives_reopen() {
    let temp = tempfile::tempdir().expect("tempdir");
    let directory = temp.path().join("packages");
    let (a, a_bytes) = pane("dev.lattice.a");
    let (b, b_bytes) = pane("dev.lattice.b");
    let mut cache = open(&directory);
    cache.install(&a, &a_bytes).expect("install a");
    cache.install(&b, &b_bytes).expect("install b");
    drop(cache);

    let mut reopened = open(&directory);
    assert_eq!(reopened.len(), 2);
    assert_eq!(reopened.bytes(), a_bytes.len() + b_bytes.len());
    assert_eq!(reopened.read(&a).expect("read a"), Some(a_bytes));
    assert_eq!(reopened.read(&b).expect("read b"), Some(b_bytes));
}

#[test]
fn install_writes_one_file_named_by_id_and_no_temporary_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (a, a_bytes) = pane("dev.lattice.a");
    let mut cache = open(temp.path());
    cache.install(&a, &a_bytes).expect("install");
    assert_eq!(
        names(temp.path()),
        BTreeSet::from([a.to_string(), MARKER.to_owned()])
    );
    assert_eq!(
        fs::read(temp.path().join(a.to_string())).expect("read"),
        a_bytes
    );
}

/// The cache marker file of PP-54.
const MARKER: &str = ".lattice-package-cache";

#[test]
fn corrupt_file_on_disk_discarded_on_open() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (a, a_bytes) = pane("dev.lattice.a");
    let (b, b_bytes) = pane("dev.lattice.b");
    let mut cache = open(temp.path());
    cache.install(&a, &a_bytes).expect("install a");
    cache.install(&b, &b_bytes).expect("install b");
    drop(cache);
    fs::write(
        temp.path().join(b.to_string()),
        &b_bytes[..b_bytes.len() / 2],
    )
    .expect("corrupt");
    let leftover = format!(".{a}.tmp.7.0");
    fs::write(temp.path().join(&leftover), b"partial").expect("leftover");
    let upper = a.to_string().to_uppercase();
    fs::write(temp.path().join(&upper), &a_bytes).expect("upper");

    let store = FsStore::open(temp.path()).expect("store");
    let (cache, discarded) = PackageCache::open(store).expect("open");
    let got: Vec<(StoreEntry, DiscardReason)> = discarded
        .iter()
        .map(|item| (item.entry().clone(), item.reason()))
        .collect();
    let mut want = vec![
        (
            StoreEntry::Package(b),
            DiscardReason::Invalid(PackageError::HashMismatch),
        ),
        (StoreEntry::Temp(leftover), DiscardReason::Temp),
        (StoreEntry::Foreign(upper.clone()), DiscardReason::Foreign),
    ];
    want.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(got, want);
    let removed: Vec<bool> = discarded
        .iter()
        .map(|item| item.reason().removes())
        .collect();
    assert_eq!(removed, [true, true, false], "PP-56");
    assert_eq!(cache.iter().map(|(id, _)| *id).collect::<Vec<_>>(), vec![a]);
    assert_eq!(
        names(temp.path()),
        BTreeSet::from([a.to_string(), upper, MARKER.to_owned()])
    );
}

#[test]
fn open_refuses_a_non_empty_directory_without_the_marker() {
    let temp = tempfile::tempdir().expect("tempdir");
    fs::write(temp.path().join(".bashrc"), b"export X=1").expect("dotfile");
    let refused = FsStore::open(temp.path());
    assert!(
        matches!(refused, Err(CacheError::NotCacheDirectory)),
        "{refused:?}"
    );
    assert_eq!(
        refused.map(|_| ()).map_err(|error| error.code()),
        Err("package_cache.not_cache_directory")
    );
    assert_eq!(names(temp.path()), BTreeSet::from([".bashrc".to_owned()]));
}

#[test]
fn a_crashed_marker_creation_does_not_block_the_next_open() {
    let temp = tempfile::tempdir().expect("tempdir");
    let leftover = format!("{MARKER}.tmp");
    fs::write(temp.path().join(&leftover), b"lattice-pack").expect("leftover");
    let store = FsStore::open(temp.path()).expect("store");
    let (_, discarded) = PackageCache::open(store).expect("open");
    assert!(discarded.iter().all(|item| item.reason().removes()));
    assert_eq!(names(temp.path()), BTreeSet::from([MARKER.to_owned()]));
    assert_eq!(
        fs::read(temp.path().join(MARKER)).expect("marker"),
        b"lattice-package-cache 1\n"
    );
}

#[test]
fn open_refuses_an_unknown_marker_format() {
    let temp = tempfile::tempdir().expect("tempdir");
    fs::write(temp.path().join(MARKER), b"lattice-package-cache 99\n").expect("marker");
    let refused = FsStore::open(temp.path());
    assert!(
        matches!(refused, Err(CacheError::UnsupportedFormat)),
        "{refused:?}"
    );
}

#[test]
fn foreign_items_survive_open() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (a, a_bytes) = pane("dev.lattice.a");
    drop(open(temp.path()));
    fs::write(temp.path().join("notes.txt"), b"keep me").expect("foreign");
    fs::create_dir(temp.path().join(a.to_string())).expect("directory named by id");
    let outside = tempfile::tempdir().expect("outside");
    let target = outside.path().join("target");
    fs::write(&target, &a_bytes).expect("target");
    let (b, _) = pane("dev.lattice.b");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, temp.path().join(b.to_string())).expect("symlink");

    let store = FsStore::open(temp.path()).expect("store");
    let (cache, discarded) = PackageCache::open(store).expect("open");
    assert!(cache.is_empty());
    assert!(
        discarded
            .iter()
            .all(|item| item.reason() == DiscardReason::Foreign),
        "{discarded:?}"
    );
    let mut want = BTreeSet::from(["notes.txt".to_owned(), a.to_string(), MARKER.to_owned()]);
    if cfg!(unix) {
        want.insert(b.to_string());
    }
    assert_eq!(names(temp.path()), want);
    assert_eq!(fs::read(&target).expect("target kept"), a_bytes);
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_names_are_foreign_and_kept() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let temp = tempfile::tempdir().expect("tempdir");
    drop(open(temp.path()));
    let name = OsStr::from_bytes(b"bad\xffname");
    if fs::write(temp.path().join(name), b"x").is_err() {
        // This filesystem enforces UTF-8 names, so the case cannot arise.
        return;
    }
    let store = FsStore::open(temp.path()).expect("store");
    let (_, discarded) = PackageCache::open(store).expect("open");
    assert_eq!(discarded.len(), 1);
    assert_eq!(discarded[0].reason(), DiscardReason::Foreign);
    assert!(temp.path().join(name).exists());
}

#[test]
fn a_second_opener_is_locked_out() {
    let temp = tempfile::tempdir().expect("tempdir");
    let first = FsStore::open(temp.path()).expect("first");
    let refused = FsStore::open(temp.path());
    assert!(matches!(refused, Err(CacheError::Locked)), "{refused:?}");
    drop(first);
    assert!(FsStore::open(temp.path()).is_ok());
}
