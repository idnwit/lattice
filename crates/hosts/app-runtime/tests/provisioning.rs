//! R5 exit checks 3 and 5 through the runtime: what a deck offers is what
//! runs, the selected version is the higher one, a reopened cache transfers
//! nothing, and a runner importing an ungranted capability never runs.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::fs;
use std::path::Path;

use common::{World, built_in, demo_iid, runtime};
use lattice_app_host::{AppHostError, InstancePhase};
use lattice_app_package::{Package, PackageId};
use lattice_app_package_build::build_package;
use lattice_package_cache::{FsStore, MemoryStore, PackageCache};
use lattice_sample_package::{APP_ID, CANONICAL_PACKAGE_ID, RUNNER_COMPONENT, VIEWER_COMPONENT};
use lattice_wasm_engine::WasmEngineError;

/// A runtime-function-importing component from the wasm-engine fixtures:
/// it imports `evil`, which v1 never grants (WR-19, WR-20, WA-2).
const IMPORTING_COMPONENT: &[u8] =
    include_bytes!("../../wasm-engine/fixtures/bin/imported.component.wasm");

fn sample_manifest() -> String {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/sample/package/manifest.toml");
    fs::read_to_string(path).expect("sample manifest")
}

/// The sample package rebuilt with `version` and `runner`.
fn sample_variant(version: &str, runner: &[u8]) -> Package {
    let manifest =
        sample_manifest().replace("version = \"0.1.0\"", &format!("version = \"{version}\""));
    build_package(&manifest, Some(runner.to_vec()), VIEWER_COMPONENT.to_vec())
        .expect("variant builds")
}

fn demo_package() -> Package {
    Package::decode(lattice_demo_package::PACKAGE_BYTES).expect("demo package")
}

fn sample_package() -> Package {
    Package::decode(lattice_sample_package::PACKAGE_BYTES).expect("sample package")
}

fn memory_world(embedded: &[Package]) -> World<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    World::connect(runtime(cache), embedded)
}

/// Waits until every offered package is cached.
fn provisioned<S: lattice_package_cache::PackageStore + 'static>(
    world: &mut World<S>,
    count: usize,
) {
    world.until("provisioned", |world| {
        world.worker.runtime.packages().cache().len() == count
    });
}

// PP-19: with two versions of one app desired, the higher one is selected,
// and a new pane instance runs on it (PP-17).
#[test]
fn the_higher_sample_version_wins_and_new_instances_run_on_it() {
    let newer = sample_variant("0.2.0", RUNNER_COMPONENT);
    let mut world = memory_world(&[demo_package(), sample_package(), newer.clone()]);
    provisioned(&mut world, 3);
    let iid = world.create_ok(APP_ID);
    let status = world
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("sample instance");
    assert_eq!(
        status.package_id,
        newer.id().to_string(),
        "case=newer-selected"
    );
    assert_ne!(
        status.package_id, CANONICAL_PACKAGE_ID,
        "case=older-not-selected"
    );
    assert_eq!(status.phase, InstancePhase::Running);
}

// PP-9, PP-13: after a worker restart over the same durable cache, the
// second connect fetches no package and the demo runs again.
#[test]
fn a_reopened_cache_transfers_zero_packages_and_reconciles_the_demo() {
    let dir = tempfile::tempdir().expect("tempdir");
    let open = || {
        let store = FsStore::open(dir.path()).expect("store");
        PackageCache::open(store).expect("cache").0
    };
    let mut first = World::connect(runtime(open()), &built_in());
    first.until("first-demo", |world| {
        world.worker.phase(&demo_iid()) == Some(InstancePhase::Running)
    });
    provisioned(&mut first, 2);
    assert_eq!(first.worker.fetches, 2, "case=first-connect-fetches");
    drop(first.shutdown());

    let mut second = World::connect(runtime(open()), &built_in());
    assert_eq!(
        second.worker.runtime.packages().cache().len(),
        2,
        "case=cache-survives"
    );
    second.until("second-demo", |world| {
        world.worker.phase(&demo_iid()) == Some(InstancePhase::Running)
    });
    second.settle();
    assert_eq!(second.worker.fetches, 0, "case=zero-fetches");
}

// R5 exit check 3, WR-19, WA-2: a provisioned package whose runner imports
// an ungranted capability never instantiates; its instance ends `failed`
// with the engine's refusal, and the demo keeps running.
#[test]
fn a_runner_importing_an_ungranted_capability_never_runs() {
    let importing = sample_variant("0.1.0", IMPORTING_COMPONENT);
    let mut world = memory_world(&[demo_package(), importing]);
    world.until("demo-running", |world| {
        world.worker.phase(&demo_iid()) == Some(InstancePhase::Running)
    });
    provisioned(&mut world, 2);
    let iid = world.create_ok(APP_ID);
    let status = world
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("instance record");
    assert_eq!(status.phase, InstancePhase::Failed, "case=failed");
    assert!(!status.has_live_runner, "case=never-ran");
    let refused = AppHostError::Runner(WasmEngineError::ForbiddenImport {
        name: "evil".to_owned(),
    });
    assert_eq!(world.worker.runtime.host().host_error(), Some(&refused));
    assert_eq!(
        world.worker.phase(&demo_iid()),
        Some(InstancePhase::Running),
        "case=demo-unaffected"
    );
    let canonical = PackageId::parse(CANONICAL_PACKAGE_ID).expect("id");
    assert!(
        !world
            .worker
            .runtime
            .packages()
            .desired()
            .contains(&canonical),
        "case=only-offered-packages-are-desired"
    );
}
