//! Property test with a fixed seed (`.rules/verification.md` › CI): over
//! any sequence of installs, tampered installs, on-disk corruption, foreign
//! files, and reopens, the reopened index equals the set of valid package
//! files recomputed from scratch, and nothing valid is lost (PP-9, PP-14,
//! PP-38).
#![expect(clippy::expect_used, reason = "test setup failures are test failures")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use lattice_app_package::{InstanceMode, Manifest, Package, PackageId, Runner};
use lattice_package_cache::{FsStore, PackageCache};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

const POOL: [(&str, &str, InstanceMode); 6] = [
    ("dev.lattice.a", "1.0.0", InstanceMode::Pane),
    ("dev.lattice.a", "2.0.0", InstanceMode::Worker),
    ("dev.lattice.b", "1.0.0", InstanceMode::Project),
    ("dev.lattice.b", "1.1.0", InstanceMode::Project),
    ("dev.lattice.c", "1.0.0", InstanceMode::Pane),
    ("dev.lattice.c", "1.0.1", InstanceMode::Worker),
];

#[derive(Clone, Debug)]
enum Op {
    Install(usize),
    InstallTampered(usize),
    CorruptOnDisk(usize),
    PlantForeign(u8),
    PlantTemp(usize, u8),
    Reopen,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0..POOL.len()).prop_map(Op::Install),
        1 => (0..POOL.len()).prop_map(Op::InstallTampered),
        1 => (0..POOL.len()).prop_map(Op::CorruptOnDisk),
        1 => any::<u8>().prop_map(Op::PlantForeign),
        1 => (0..POOL.len(), any::<u8>()).prop_map(|(index, tag)| Op::PlantTemp(index, tag)),
        2 => Just(Op::Reopen),
    ]
}

fn pool() -> Vec<(PackageId, Vec<u8>)> {
    POOL.iter()
        .map(|(app, version, mode)| {
            let manifest = Manifest::try_new(
                (*app).to_owned(),
                version,
                "lattice:app@1.0.0",
                *mode,
                Runner::Wasm,
                Vec::new(),
            )
            .expect("valid manifest");
            let bytes = Package::try_new(manifest, Some(b"r".to_vec()), b"v".to_vec())
                .expect("valid package")
                .encode();
            (PackageId::of_bytes(&bytes), bytes)
        })
        .collect()
}

/// Recomputes from scratch the valid package files in `directory`.
fn valid_files(directory: &Path) -> BTreeMap<PackageId, usize> {
    let mut valid = BTreeMap::new();
    for item in fs::read_dir(directory).expect("read dir") {
        let item = item.expect("item");
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(id) = PackageId::parse(&name) else {
            continue;
        };
        let bytes = fs::read(item.path()).expect("read");
        if Package::decode_verified(&bytes, &id).is_ok() {
            valid.insert(id, bytes.len());
        }
    }
    valid
}

fn indexed(cache: &PackageCache<FsStore>) -> BTreeMap<PackageId, usize> {
    cache
        .iter()
        .map(|(id, cached)| (*id, cached.len()))
        .collect()
}

fn one_mode_per_app(cache: &PackageCache<FsStore>) -> bool {
    let mut modes = BTreeMap::new();
    cache.iter().all(|(_, cached)| {
        let manifest = cached.manifest();
        *modes
            .entry(manifest.id().to_owned())
            .or_insert(manifest.instance_mode())
            == manifest.instance_mode()
    })
}

/// The cache marker file of PP-54.
const MARKER: &str = ".lattice-package-cache";

fn reopen(
    cache: PackageCache<FsStore>,
    directory: &Path,
    foreign: &BTreeSet<String>,
) -> PackageCache<FsStore> {
    drop(cache);
    let oracle = valid_files(directory);
    let store = FsStore::open(directory).expect("store");
    let (cache, _) = PackageCache::open(store).expect("open");
    assert_eq!(indexed(&cache), oracle, "index equals the valid files");
    let names: BTreeSet<String> = fs::read_dir(directory)
        .expect("read dir")
        .map(|item| {
            item.expect("item")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let mut kept: BTreeSet<String> = oracle.keys().map(ToString::to_string).collect();
    kept.extend(foreign.iter().cloned());
    kept.insert(MARKER.to_owned());
    assert_eq!(
        names, kept,
        "open removes invalid packages and temporary files, never foreign files"
    );
    cache
}

fn run(ops: &[Op]) {
    let temp = tempfile::tempdir().expect("tempdir");
    let directory = temp.path();
    let pool = pool();
    let (mut cache, _) =
        PackageCache::open(FsStore::open(directory).expect("store")).expect("open");
    let mut corrupted = BTreeSet::new();
    let mut foreign = BTreeSet::new();
    for op in ops {
        match op {
            Op::Install(index) => {
                let (id, bytes) = &pool[*index];
                if cache.install(id, bytes).is_ok() {
                    assert!(cache.get(id).is_some(), "an accepted install is cached");
                }
            }
            Op::InstallTampered(index) => {
                let (id, bytes) = &pool[*index];
                let before = indexed(&cache);
                let mut tampered = bytes.clone();
                tampered.push(0);
                assert!(cache.install(id, &tampered).is_err(), "PP-14 refuses");
                assert_eq!(indexed(&cache), before, "a refusal changes nothing");
            }
            Op::CorruptOnDisk(index) => {
                let (id, bytes) = &pool[*index];
                let path = directory.join(id.to_string());
                if path.exists() {
                    fs::write(&path, &bytes[..bytes.len() / 2]).expect("corrupt");
                    corrupted.insert(*id);
                }
            }
            Op::PlantForeign(tag) => {
                let name = format!(".junk{tag}");
                fs::write(directory.join(&name), [*tag]).expect("foreign");
                foreign.insert(name);
            }
            Op::PlantTemp(index, tag) => {
                let name = format!(".{}.tmp.9.{tag}", pool[*index].0);
                fs::write(directory.join(name), [*tag]).expect("temp");
            }
            Op::Reopen => {
                let survivors: BTreeSet<PackageId> = cache
                    .iter()
                    .map(|(id, _)| *id)
                    .filter(|id| !corrupted.contains(id))
                    .collect();
                cache = reopen(cache, directory, &foreign);
                let after: BTreeSet<PackageId> = cache.iter().map(|(id, _)| *id).collect();
                assert_eq!(after, survivors, "reopen loses only corrupted packages");
                corrupted.clear();
            }
        }
        assert!(one_mode_per_app(&cache), "PP-6 holds");
        let total: usize = cache.iter().map(|(_, cached)| cached.len()).sum();
        assert_eq!(cache.bytes(), total, "byte accounting is conserved");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_00c4),
        ..ProptestConfig::default()
    })]

    #[test]
    fn index_equals_the_valid_files_across_reopens(ops in proptest::collection::vec(op(), 1..24)) {
        run(&ops);
    }
}
