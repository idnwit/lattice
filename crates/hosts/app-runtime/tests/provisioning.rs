//! R5 exit checks 3 and 5 through the runtime: what a deck offers is what
//! runs, the selected version is the higher one, a reopened cache transfers
//! nothing, a runner importing an ungranted capability never runs, a
//! manifest carrying a capability section never decodes, and a failed
//! random source only defers reconciliation.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{World, built_in, demo_iid, runtime, runtime_with_entropy};
use lattice_app_host::{AppHostError, InstancePhase};
use lattice_app_package::{
    InstanceMode, Package, PackageError, PackageId, Runner, encode_canonical,
};
use lattice_app_package_build::build_package;
use lattice_app_runtime::{RuntimeError, WorkerRuntime};
use lattice_package_cache::{CacheError, FsStore, MemoryStore, PackageCache};
use lattice_sample_package::{APP_ID, CANONICAL_PACKAGE_ID, RUNNER_COMPONENT, VIEWER_COMPONENT};
use lattice_wasm_engine::{EngineLimits, WasmEngine, WasmEngineError};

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

/// Waits until every offered package is cached and reconciled.
fn provisioned<S: lattice_package_cache::PackageStore + 'static>(
    world: &mut World<S>,
    count: usize,
) {
    world.until_provisioned(count);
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

/// The canonical manifest record of MF-8, fields in table order, with an
/// optional MF-15 `[[spawn]]` section appended where a v1 manifest ends.
#[derive(serde::Serialize)]
struct ManifestRecord {
    id: String,
    version: String,
    api: String,
    instance_mode: InstanceMode,
    runner: Runner,
    extensions: Vec<String>,
}

#[derive(serde::Serialize)]
struct ManifestWithSpawn {
    manifest: ManifestRecord,
    spawn: Vec<String>,
}

#[derive(serde::Serialize)]
struct PackageRecord<M> {
    manifest: M,
    runner: Option<Vec<u8>>,
    viewer: Vec<u8>,
}

fn sample_record() -> ManifestRecord {
    ManifestRecord {
        id: APP_ID.to_owned(),
        version: "0.1.0".to_owned(),
        api: "lattice:app@1.0.0".to_owned(),
        instance_mode: InstanceMode::Pane,
        runner: Runner::Wasm,
        extensions: Vec::new(),
    }
}

fn package_bytes<M: serde::Serialize>(manifest: M) -> Vec<u8> {
    encode_canonical(&PackageRecord {
        manifest,
        runner: Some(RUNNER_COMPONENT.to_vec()),
        viewer: VIEWER_COMPONENT.to_vec(),
    })
}

// MF-15, MF-16, PP-37: the canonical manifest record has no capability
// field, so a package whose manifest carries a section fails decoding even
// with a matching hash; the worker cache and the reconciler only accept
// bytes that pass `decode_verified`.
#[test]
fn a_canonical_manifest_carrying_a_capability_section_is_refused() {
    // Control: the mirror record is exactly the committed sample package.
    let plain = package_bytes(sample_record());
    assert_eq!(plain, lattice_sample_package::PACKAGE_BYTES, "case=mirror");

    let spawning = package_bytes(ManifestWithSpawn {
        manifest: sample_record(),
        spawn: vec!["sh".to_owned()],
    });
    let id = PackageId::of_bytes(&spawning);
    let refused = Package::decode_verified(&spawning, &id);
    assert!(
        matches!(
            refused,
            Err(PackageError::Malformed | PackageError::NonCanonical)
        ),
        "case=refused: {refused:?}"
    );
    let (mut cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    assert!(
        matches!(cache.install(&id, &spawning), Err(CacheError::Invalid(_))),
        "case=cache-refuses"
    );
    assert!(cache.get(&id).is_none(), "case=not-cached");
}

/// A source that answers its first two draws, the `/instances` and
/// `/workspace` incarnations, then fails `failures` draws, then answers
/// with distinct nonzero bytes.
fn flaky_entropy(mut failures: u32) -> lattice_app_service::Entropy {
    let mut next = 0_u8;
    let mut construction_draws = 2_u8;
    Box::new(move |out| {
        if construction_draws > 0 {
            construction_draws -= 1;
        } else if failures > 0 {
            failures -= 1;
            return false;
        }
        for byte in out.iter_mut() {
            next = next.wrapping_add(1).max(1);
            *byte = next;
        }
        true
    })
}

// SP-73: the `/instances` and `/workspace` incarnations come from the
// injected source, so a failed source fails construction instead of
// registering the streams.
#[test]
fn a_failed_random_source_fails_construction() {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let built = WorkerRuntime::with_entropy(cache, engine, Box::new(|_| false));
    assert_eq!(built.err(), Some(RuntimeError::Entropy));
}

// SP-73: a failed random source defers the reconcile, and the runtime
// wakes itself to retry; no other traffic is needed.
#[test]
fn a_failed_random_source_defers_the_reconcile_and_wakes_to_retry() {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let mut world = World::connect(
        runtime_with_entropy(cache, flaky_entropy(1)),
        &[demo_package()],
    );
    // The pump that caches the package attempts the reconcile, which fails.
    provisioned(&mut world, 1);
    assert_eq!(world.worker.phase(&demo_iid()), None, "case=deferred");

    // From here only the runtime's own wake drives it.
    let timer = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("timer");
    let runtime = &mut world.worker.runtime;
    let deadline = Instant::now() + Duration::from_secs(5);
    while runtime_phase(runtime) != Some(InstancePhase::Running) {
        assert!(Instant::now() < deadline, "case=retry timed out");
        timer
            .block_on(async { tokio::time::timeout(Duration::from_secs(2), runtime.ready()).await })
            .expect("case=ready wakes for the retry");
        runtime.pump(Instant::now()).expect("pump");
    }
}

fn runtime_phase<S: lattice_package_cache::PackageStore>(
    runtime: &lattice_app_runtime::WorkerRuntime<S>,
) -> Option<InstancePhase> {
    runtime
        .host()
        .instance_status(demo_iid().as_str())
        .map(|status| status.phase)
}
