//! The cache over [`FsStore`]: durability across reopen (PP-9) and
//! discarding of corrupt or foreign files.
#![expect(clippy::expect_used, reason = "test setup failures are test failures")]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use lattice_app_package::{InstanceMode, Manifest, Package, PackageError, PackageId, Runner};
use lattice_package_cache::{DiscardReason, FsStore, PackageCache, StoreEntry};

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
    assert_eq!(names(temp.path()), BTreeSet::from([a.to_string()]));
    assert_eq!(
        fs::read(temp.path().join(a.to_string())).expect("read"),
        a_bytes
    );
}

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
        (StoreEntry::Foreign(leftover), DiscardReason::Foreign),
        (StoreEntry::Foreign(upper), DiscardReason::Foreign),
    ];
    want.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(got, want);
    assert_eq!(cache.iter().map(|(id, _)| *id).collect::<Vec<_>>(), vec![a]);
    assert_eq!(names(temp.path()), BTreeSet::from([a.to_string()]));
}
