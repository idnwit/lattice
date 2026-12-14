//! R6 instance recovery through the runtime: durable creation facts,
//! restart with unchanged `iid` and reset state, failed restores for
//! unavailable packages or projects, closed instances never resurrected,
//! and corrupt/oversized store startup refusal (IDR-1 to IDR-13).
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::collections::BTreeSet;
use std::path::Path;

use common::{PROJECT, World, built_in};
use lattice_app_host::{CreationFact, InstancePhase, ProjectId};
use lattice_app_package::{InstanceMode, Package, PackageId};
use lattice_app_runtime::{
    IDIR_STORE_FILE, IDIR_STORE_MAX_BYTES, InstanceStore, StateSchema, WorkerRuntime,
};
use lattice_app_service::Entropy;
use lattice_package_cache::{FsStore, MemoryStore, PackageCache, PackageStore};
use lattice_sample_package::{APP_ID, CANONICAL_PACKAGE_ID};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_wasm_runtime::{IntentResult, decode_intent_result};
use lattice_workspace::{
    INSTANCES_STREAM, InstanceCloseRequest, InstanceCloseResponse, InstanceCreateRequest,
    InstanceId, METHOD_INSTANCE_CLOSE, METHOD_INSTANCE_CREATE, METHOD_PLACEMENT_ATTACH,
    METHOD_PLACEMENT_DETACH, METHOD_SESSION_CREATE, METHOD_TAB_CREATE, PlacementAttachRequest,
    PlacementAttachResponse, PlacementDetachRequest, PlacementDetachResponse, SessionCreateRequest,
    SessionCreateResponse, TabCreateRequest, TabCreateResponse, decode_canonical, encode_canonical,
    instance_state_stream_name,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::time::Instant;

fn os_entropy() -> Entropy {
    Box::new(|out| getrandom::fill(out).is_ok())
}

/// A random source filling every byte with `byte`; two lifetimes draw
/// different nonzero incarnations.
fn filled(byte: u8) -> Entropy {
    Box::new(move |out: &mut [u8]| {
        out.fill(byte);
        true
    })
}

fn open_cache(dir: &Path) -> PackageCache<FsStore> {
    let store = FsStore::open(dir.join("packages")).expect("package store");
    PackageCache::open(store).expect("package cache").0
}

/// A runtime over `dir` and `cache`: the stored instance facts, the demo
/// schema, and `projects`.
fn runtime_over_cache<S: PackageStore>(
    dir: &Path,
    cache: PackageCache<S>,
    projects: BTreeSet<ProjectId>,
    entropy: Entropy,
) -> WorkerRuntime<S> {
    let (store, facts) = InstanceStore::load(dir).expect("instance store loads");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let mut runtime = WorkerRuntime::with_entropy(cache, engine, entropy).expect("runtime");
    runtime.register_schema(
        lattice_demo_package::APP_ID,
        StateSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: lattice_demo_package::demo_registry,
        },
    );
    let mut runtime = runtime.with_instance_store(store, facts);
    runtime.set_projects(projects);
    runtime
}

/// A durable runtime over `dir`: the stored instance facts, the durable
/// package cache, the demo schema, and `projects`.
fn recovery_runtime_in(
    dir: &Path,
    projects: BTreeSet<ProjectId>,
    entropy: Entropy,
) -> WorkerRuntime<FsStore> {
    runtime_over_cache(dir, open_cache(dir), projects, entropy)
}

/// A restart over an empty memory cache: the recorded package must wait
/// for provisioning instead of failing as unavailable.
fn memory_recovery_runtime(dir: &Path) -> WorkerRuntime<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    runtime_over_cache(
        dir,
        cache,
        BTreeSet::from([ProjectId::new(PROJECT).expect("project")]),
        filled(0x22),
    )
}

fn demo_package() -> Package {
    Package::decode(lattice_demo_package::PACKAGE_BYTES).expect("demo package")
}

fn fixture_projects() -> BTreeSet<ProjectId> {
    BTreeSet::from([ProjectId::new(PROJECT).expect("project")])
}

fn recovery_runtime(dir: &Path, entropy: Entropy) -> WorkerRuntime<FsStore> {
    recovery_runtime_in(
        dir,
        BTreeSet::from([ProjectId::new(PROJECT).expect("project")]),
        entropy,
    )
}

fn state_count<S: PackageStore>(world: &World<S>, iid: &InstanceId) -> Option<f64> {
    let stream = instance_state_stream_name(iid);
    let Some(lattice_sync_state::Node::Map(entries)) =
        world.worker.runtime.host().owner().state(&stream)
    else {
        return None;
    };
    match entries.get("count") {
        Some(lattice_sync_state::Node::Number(count)) => Some(count.get()),
        _ => None,
    }
}

fn directory_record(world: &World<FsStore>, iid: &InstanceId) -> Option<lattice_sync_state::Node> {
    let Some(lattice_sync_state::Node::Map(records)) =
        world.worker.runtime.host().owner().state("/instances")
    else {
        return None;
    };
    records.get(iid.as_str()).cloned()
}

fn record_field(world: &World<FsStore>, iid: &InstanceId, field: &str) -> Option<String> {
    let lattice_sync_state::Node::Object(object) = directory_record(world, iid)? else {
        return None;
    };
    match object.fields.get(field) {
        Some(lattice_sync_state::Node::String(value)) => Some(value.clone()),
        _ => None,
    }
}

fn directory_record_generic<S: PackageStore>(
    runtime: &WorkerRuntime<S>,
    iid: &str,
) -> Option<lattice_sync_state::Node> {
    let lattice_sync_state::Node::Map(records) = runtime.host().owner().state(INSTANCES_STREAM)?
    else {
        return None;
    };
    records.get(iid).cloned()
}

fn call<Q: Serialize, A: DeserializeOwned + Serialize>(
    world: &mut World<FsStore>,
    method: &str,
    request: &Q,
) -> A {
    let bytes = world
        .call(method, encode_canonical(request))
        .unwrap_or_else(|| panic!("case={method} answers"));
    decode_canonical(&bytes).expect("canonical answer")
}

fn write_fact(dir: &Path, iid: &str, app: &str, package: &str, project: &str) {
    let text = format!(
        "[[instances]]\niid = \"{iid}\"\napp = \"{app}\"\npackage = \"{package}\"\nmode = \"pane\"\nproject = \"{project}\"\nparams = \"\"\n"
    );
    std::fs::write(dir.join(IDIR_STORE_FILE), text).expect("seed store");
}

// IDR-1, IDR-4, IDR-6, IDR-7: a restarted pane instance keeps its iid,
// serves fresh initial state under a new stream incarnation, and leaves
// scoped instances to reconciliation.
#[test]
fn a_restarted_pane_instance_keeps_its_iid_and_resets_state() {
    let dir = tempfile::tempdir().expect("data dir");
    let iid = {
        let mut world = World::connect(recovery_runtime(dir.path(), os_entropy()), &built_in());
        world.until_provisioned(2);
        world.until("demo-running", |world| {
            world.worker.phase(&common::demo_iid()) == Some(InstancePhase::Running)
        });
        let iid = world.create_ok(APP_ID);
        world.until("pane-running", |world| {
            world.worker.phase(&iid) == Some(InstancePhase::Running)
        });
        let answer = world.intent(APP_ID, &iid, "bump").expect("bump answers");
        assert_eq!(decode_intent_result(&answer), Ok(IntentResult::Ok));
        assert_eq!(state_count(&world, &iid), Some(1.0), "case=before restart");
        let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
        assert_eq!(facts.len(), 1, "case=only the pane fact is stored");
        assert_eq!(facts[0].iid(), &iid, "case=stored iid");
        drop(world.shutdown());
        iid
    };

    let mut second = World::connect(recovery_runtime(dir.path(), filled(0x22)), &built_in());
    second.until("restored-running", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Running)
    });
    let status = second
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("restored instance");
    assert_eq!(status.app_id, APP_ID, "case=app");
    assert_eq!(status.package_id, CANONICAL_PACKAGE_ID, "case=package");
    assert_eq!(status.phase, InstancePhase::Running, "case=phase");
    assert!(status.has_live_runner, "case=runner");
    assert_eq!(state_count(&second, &iid), Some(0.0), "case=state reset");
    let stream = instance_state_stream_name(&iid);
    assert_eq!(
        second.worker.runtime.host().owner().tip(&stream),
        Some(0),
        "case=fresh stream tip"
    );
    assert!(
        directory_record(&second, &iid).is_some(),
        "case=directory record"
    );
    assert_eq!(
        record_field(&second, &iid, "mode").as_deref(),
        Some("pane"),
        "case=pane mode"
    );
    assert_eq!(
        record_field(&second, &iid, "phase").as_deref(),
        Some("running"),
        "case=running phase"
    );
    assert_eq!(
        record_field(&second, &iid, "project").as_deref(),
        Some(PROJECT),
        "case=project binding"
    );
    // IDR-2: only the pane fact is stored; the worker singleton reconciles.
    let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
    assert_eq!(facts.len(), 1, "case=scoped not stored");
    assert_eq!(facts[0].iid(), &iid, "case=stored pane iid");
    second.until("scoped-reconciled", |world| {
        world.worker.phase(&common::demo_iid()) == Some(InstancePhase::Running)
    });
    assert!(
        second
            .worker
            .runtime
            .host()
            .owner()
            .state(INSTANCES_STREAM)
            .is_some(),
        "case=scoped reconciled"
    );
    let first_incarnation = status.incarnation;
    drop(second.shutdown());

    let mut third = World::connect(recovery_runtime(dir.path(), filled(0x33)), &built_in());
    third.until("restored-again", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Running)
    });
    let again = third
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("restored instance");
    assert_ne!(
        first_incarnation, again.incarnation,
        "case=ID-37 fresh incarnation across restarts"
    );
    drop(third.shutdown());
}

// IDR-12: an explicitly closed pane instance never resurrects.
#[test]
fn a_closed_pane_instance_is_not_resurrected() {
    let dir = tempfile::tempdir().expect("data dir");
    let iid = {
        let mut world = World::connect(recovery_runtime(dir.path(), os_entropy()), &built_in());
        world.until_provisioned(2);
        let iid = world.create_ok(APP_ID);
        world.until("pane-running", |world| {
            world.worker.phase(&iid) == Some(InstancePhase::Running)
        });
        assert_eq!(world.close(&iid), InstanceCloseResponse::Ok, "case=close");
        world.settle();
        assert!(!world.worker.has_record(&iid), "case=record removed");
        let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
        assert!(facts.is_empty(), "case=fact deleted before close");
        drop(world.shutdown());
        iid
    };
    let mut world = World::connect(recovery_runtime(dir.path(), filled(0x22)), &built_in());
    world.settle();
    assert!(
        world
            .worker
            .runtime
            .host()
            .instance_status(iid.as_str())
            .is_none(),
        "case=not resurrected"
    );
    assert!(!world.worker.has_record(&iid), "case=no record");
    drop(world.shutdown());
}

// IM-12, IDR-12: the last placement detach closes the pane instance and
// its deletion removes the creation fact, so it never resurrects.
#[test]
fn a_detached_last_placement_pane_is_not_resurrected() {
    let dir = tempfile::tempdir().expect("data dir");
    let iid = {
        let mut world = World::connect(recovery_runtime(dir.path(), os_entropy()), &built_in());
        world.until_provisioned(2);
        let iid = world.create_ok(APP_ID);
        world.until("pane-running", |world| {
            world.worker.phase(&iid) == Some(InstancePhase::Running)
        });
        let session: SessionCreateResponse = call(
            &mut world,
            METHOD_SESSION_CREATE,
            &SessionCreateRequest {
                project: PROJECT.to_owned(),
                title: "Build".to_owned(),
            },
        );
        let SessionCreateResponse::Ok(session) = session else {
            panic!("case=session refused");
        };
        let tab: TabCreateResponse = call(
            &mut world,
            METHOD_TAB_CREATE,
            &TabCreateRequest {
                session,
                title: "Main".to_owned(),
            },
        );
        let TabCreateResponse::Ok(tab) = tab else {
            panic!("case=tab refused");
        };
        let attach: PlacementAttachResponse = call(
            &mut world,
            METHOD_PLACEMENT_ATTACH,
            &PlacementAttachRequest {
                tab,
                instance: iid.as_str().to_owned(),
            },
        );
        let PlacementAttachResponse::Ok(placement) = attach else {
            panic!("case=attach refused");
        };
        let detach: PlacementDetachResponse = call(
            &mut world,
            METHOD_PLACEMENT_DETACH,
            &PlacementDetachRequest { placement },
        );
        assert_eq!(detach, PlacementDetachResponse::Ok, "case=detach");
        world.settle();
        assert!(!world.worker.has_record(&iid), "case=closed by detach");
        let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
        assert!(facts.is_empty(), "case=fact deleted");
        drop(world.shutdown());
        iid
    };
    let mut world = World::connect(recovery_runtime(dir.path(), filled(0x22)), &built_in());
    world.settle();
    assert!(
        world
            .worker
            .runtime
            .host()
            .instance_status(iid.as_str())
            .is_none(),
        "case=not resurrected"
    );
    drop(world.shutdown());
}

// IDR-4, IDR-5: an unavailable package or project makes restart enter
// phase `failed` while keeping the directory record and the fact.
#[test]
fn a_missing_package_or_project_fails_the_restored_instance() {
    let iid = "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f";
    let missing_package = "1".repeat(64);
    let absent_project = "7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c";
    let cases = [
        ("missing_package", missing_package.as_str(), PROJECT),
        ("missing_project", CANONICAL_PACKAGE_ID, absent_project),
    ];
    for (name, package, project) in cases {
        let dir = tempfile::tempdir().expect("data dir");
        write_fact(dir.path(), iid, APP_ID, package, project);
        let projects = if name == "missing_project" {
            BTreeSet::new()
        } else {
            BTreeSet::from([ProjectId::new(PROJECT).expect("project")])
        };
        let mut world = World::connect(
            recovery_runtime_in(dir.path(), projects, filled(0x22)),
            &built_in(),
        );
        let instance = InstanceId::new(iid).expect("iid");
        world.until(name, |world| {
            world.worker.phase(&instance) == Some(InstancePhase::Failed)
        });
        let status = world
            .worker
            .runtime
            .host()
            .instance_status(iid)
            .expect("failed slot kept");
        assert_eq!(status.phase, InstancePhase::Failed, "case={name}");
        assert_eq!(status.app_id, APP_ID, "case={name} app");
        assert_eq!(status.package_id, package, "case={name} package");
        assert!(
            directory_record(&world, &instance).is_some(),
            "case={name} record"
        );
        assert!(
            world
                .worker
                .runtime
                .host()
                .owner()
                .state(&instance_state_stream_name(&instance))
                .is_none(),
            "case={name} no state stream"
        );
        let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
        assert_eq!(facts.len(), 1, "case={name} fact kept");
        drop(world.shutdown());
    }
}

// IDR-15: before any package inventory arrives, a missing package stays
// pending regardless of whether other packages are cached.
#[test]
fn restore_before_inventory_is_pending_with_empty_or_unrelated_cache() {
    let missing_package = "1".repeat(64);
    let iid = "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b";
    for name in ["empty_cache", "cached_other"] {
        let dir = tempfile::tempdir().expect("data dir");
        write_fact(dir.path(), iid, APP_ID, &missing_package, PROJECT);
        let store = FsStore::open(dir.path().join("packages")).expect("store");
        let (mut cache, _) = PackageCache::open(store).expect("cache");
        if name == "cached_other" {
            let demo =
                PackageId::parse(lattice_demo_package::CANONICAL_PACKAGE_ID).expect("demo id");
            cache
                .install(&demo, lattice_demo_package::PACKAGE_BYTES)
                .expect("install demo");
        }
        let mut runtime = runtime_over_cache(dir.path(), cache, fixture_projects(), filled(0x22));
        let pump = runtime.pump(Instant::now()).expect("pump");
        assert_eq!(pump.restored, 0, "case={name} unresolved");
        assert!(
            runtime.host().instance_status(iid).is_none(),
            "case={name} no slot"
        );
        assert!(
            directory_record_generic(&runtime, iid).is_none(),
            "case={name} no directory record"
        );
        let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
        assert_eq!(facts.len(), 1, "case={name} fact kept");
    }
}

// IDR-15: receiving an inventory that does not desire the recorded package
// fails the pending instance.
#[test]
fn inventory_without_the_desired_package_fails_the_pending_restore() {
    let dir = tempfile::tempdir().expect("data dir");
    let iid = "0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c";
    write_fact(dir.path(), iid, APP_ID, CANONICAL_PACKAGE_ID, PROJECT);
    let instance = InstanceId::new(iid).expect("iid");
    let mut runtime = recovery_runtime(dir.path(), filled(0x22));
    let first = runtime.pump(Instant::now()).expect("pre-inventory pump");
    assert_eq!(first.restored, 0, "case=pending before inventory");
    drop(runtime);
    let mut world = World::connect(
        recovery_runtime(dir.path(), filled(0x22)),
        &[demo_package()],
    );
    world.until("inv without package fails", |world| {
        world.worker.phase(&instance) == Some(InstancePhase::Failed)
    });
    assert!(
        directory_record(&world, &instance).is_some(),
        "case=record kept"
    );
    drop(world.shutdown());
}

// IDR-15: a cache read error makes the recorded package unavailable and
// enters phase `failed`.
#[test]
fn cache_read_error_fails_the_restored_instance() {
    let dir = tempfile::tempdir().expect("data dir");
    let store = FsStore::open(dir.path().join("packages")).expect("store");
    let (mut cache, _) = PackageCache::open(store).expect("cache");
    let sample = PackageId::parse(CANONICAL_PACKAGE_ID).expect("sample id");
    cache
        .install(&sample, lattice_sample_package::PACKAGE_BYTES)
        .expect("install sample");
    let iid = "0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d";
    write_fact(dir.path(), iid, APP_ID, CANONICAL_PACKAGE_ID, PROJECT);
    let mut runtime = runtime_over_cache(dir.path(), cache, fixture_projects(), filled(0x22));
    std::fs::remove_file(dir.path().join("packages").join(CANONICAL_PACKAGE_ID))
        .expect("remove cached bytes");
    let pump = runtime.pump(Instant::now()).expect("pump");
    assert_eq!(pump.restored, 1, "case=read error resolved");
    let status = runtime.host().instance_status(iid).expect("failed slot");
    assert_eq!(status.phase, InstancePhase::Failed, "case=failed");
}

// IM-12, IDR-12: a restored failed pane is visible to last-placement
// detach and close removes its record and fact.
#[test]
fn restored_failed_pane_closes_on_last_placement_detach() {
    let dir = tempfile::tempdir().expect("data dir");
    let missing_package = "1".repeat(64);
    let iid = "0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e";
    write_fact(dir.path(), iid, APP_ID, &missing_package, PROJECT);
    let instance = InstanceId::new(iid).expect("iid");
    let mut world = World::connect(recovery_runtime(dir.path(), filled(0x22)), &built_in());
    world.until("failed restored", |world| {
        world.worker.phase(&instance) == Some(InstancePhase::Failed)
    });
    let session: SessionCreateResponse = call(
        &mut world,
        METHOD_SESSION_CREATE,
        &SessionCreateRequest {
            project: PROJECT.to_owned(),
            title: "Build".to_owned(),
        },
    );
    let SessionCreateResponse::Ok(session) = session else {
        panic!("case=session refused");
    };
    let tab: TabCreateResponse = call(
        &mut world,
        METHOD_TAB_CREATE,
        &TabCreateRequest {
            session,
            title: "Main".to_owned(),
        },
    );
    let TabCreateResponse::Ok(tab) = tab else {
        panic!("case=tab refused");
    };
    let attach: PlacementAttachResponse = call(
        &mut world,
        METHOD_PLACEMENT_ATTACH,
        &PlacementAttachRequest {
            tab,
            instance: iid.to_owned(),
        },
    );
    let PlacementAttachResponse::Ok(placement) = attach else {
        panic!("case=attach refused: {attach:?}");
    };
    let detach: PlacementDetachResponse = call(
        &mut world,
        METHOD_PLACEMENT_DETACH,
        &PlacementDetachRequest { placement },
    );
    assert_eq!(detach, PlacementDetachResponse::Ok, "case=detach");
    world.settle();
    assert!(!world.worker.has_record(&instance), "case=record removed");
    assert!(
        world.worker.runtime.host().instance_status(iid).is_none(),
        "case=slot removed"
    );
    let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
    assert!(facts.is_empty(), "case=fact removed");
    drop(world.shutdown());
}

// IDR-12: reconciliation Stop closes a restored failed pane when its
// project is removed.
#[test]
fn restored_failed_pane_closes_on_project_removal_reconcile() {
    let dir = tempfile::tempdir().expect("data dir");
    let missing_package = "1".repeat(64);
    let iid = "0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0f";
    write_fact(dir.path(), iid, APP_ID, &missing_package, PROJECT);
    let instance = InstanceId::new(iid).expect("iid");
    let mut world = World::connect(recovery_runtime(dir.path(), filled(0x22)), &built_in());
    world.until("failed restored", |world| {
        world.worker.phase(&instance) == Some(InstancePhase::Failed)
    });
    world.worker.runtime.set_projects(BTreeSet::new());
    world.until("stop closes failed pane", |world| {
        world.worker.runtime.host().instance_status(iid).is_none()
    });
    assert!(!world.worker.has_record(&instance), "case=record removed");
    let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
    assert!(facts.is_empty(), "case=fact removed");
    drop(world.shutdown());
}

// IM-12, IDR-20: a pending last-placement close is cancelled when the
// instance gets a placement again before the retry.
#[cfg(unix)]
#[test]
fn pending_last_placement_close_cancels_when_reattached() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(recovery_runtime(dir.path(), os_entropy()), &built_in());
    world.until_provisioned(2);
    let iid = world.create_ok(APP_ID);
    world.until("pane-running", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Running)
    });
    let session: SessionCreateResponse = call(
        &mut world,
        METHOD_SESSION_CREATE,
        &SessionCreateRequest {
            project: PROJECT.to_owned(),
            title: "Build".to_owned(),
        },
    );
    let SessionCreateResponse::Ok(session) = session else {
        panic!("case=session refused");
    };
    let tab: TabCreateResponse = call(
        &mut world,
        METHOD_TAB_CREATE,
        &TabCreateRequest {
            session,
            title: "Main".to_owned(),
        },
    );
    let TabCreateResponse::Ok(tab) = tab else {
        panic!("case=tab refused");
    };
    let attach = PlacementAttachRequest {
        tab: tab.clone(),
        instance: iid.as_str().to_owned(),
    };
    let first: PlacementAttachResponse = call(&mut world, METHOD_PLACEMENT_ATTACH, &attach);
    let PlacementAttachResponse::Ok(placement) = first else {
        panic!("case=attach refused");
    };
    let original = std::fs::metadata(dir.path()).expect("meta").permissions();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500))
        .expect("read-only");
    let detached = world.call(
        METHOD_PLACEMENT_DETACH,
        encode_canonical(&PlacementDetachRequest { placement }),
    );
    assert_eq!(detached, None, "case=close failure resets detach");
    assert!(world.worker.has_record(&iid), "case=instance kept");
    let reattach = world.call(METHOD_PLACEMENT_ATTACH, encode_canonical(&attach));
    assert!(
        reattach.is_some(),
        "case=reattach answers while still read-only"
    );
    std::fs::set_permissions(dir.path(), original).expect("restore");
    world.settle();
    assert_eq!(
        world.worker.phase(&iid),
        Some(InstancePhase::Running),
        "case=reattached instance stays running"
    );
    assert!(world.worker.has_record(&iid), "case=record kept");
    let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
    assert_eq!(facts.len(), 1, "case=fact kept");
    drop(world.shutdown());
}

// IDR-1, IDR-4: with an empty cache the recorded package waits for the
// deck inventory and fetch, then the pane restarts under the same iid.
#[test]
fn a_restart_restores_the_pane_after_provisioning_from_an_empty_cache() {
    let dir = tempfile::tempdir().expect("data dir");
    let iid = "0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a";
    write_fact(dir.path(), iid, APP_ID, CANONICAL_PACKAGE_ID, PROJECT);
    let instance = InstanceId::new(iid).expect("iid");
    let mut world = World::connect(memory_recovery_runtime(dir.path()), &built_in());
    world.until("restored from provisioning", |world| {
        world.worker.phase(&instance) == Some(InstancePhase::Running)
    });
    assert_eq!(
        state_count(&world, &instance),
        Some(0.0),
        "case=initial state"
    );
    let status = world
        .worker
        .runtime
        .host()
        .instance_status(iid)
        .expect("restored instance");
    assert_eq!(status.app_id, APP_ID, "case=app");
    assert_eq!(status.package_id, CANONICAL_PACKAGE_ID, "case=package");
    drop(world.shutdown());
}

// IDR-3, WST-4, WST-6, WST-8: absent store is empty; a valid record loads;
// corrupt, empty, invalid, duplicated, over-count, non-empty-params, and
// oversized stores fail to load with their exact error classes.
#[test]
fn a_corrupt_or_oversized_store_fails_to_load() {
    let absent = tempfile::tempdir().expect("data dir");
    let (_, facts) = InstanceStore::load(absent.path()).expect("absent store");
    assert!(facts.is_empty(), "case=absent empty");

    let valid = format!(
        "[[instances]]\niid = \"0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f\"\napp = \"{APP_ID}\"\npackage = \"{CANONICAL_PACKAGE_ID}\"\nmode = \"pane\"\nproject = \"{PROJECT}\"\nparams = \"\"\n"
    );
    let control = tempfile::tempdir().expect("data dir");
    std::fs::write(control.path().join(IDIR_STORE_FILE), &valid).expect("write");
    let (_, control_facts) = InstanceStore::load(control.path()).expect("base valid record loads");
    assert_eq!(control_facts.len(), 1, "case=positive control count");
    assert_eq!(
        control_facts[0].iid().as_str(),
        "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f",
        "case=positive control iid"
    );
    assert_eq!(
        control_facts[0].app_id(),
        APP_ID,
        "case=positive control app"
    );
    assert_eq!(
        control_facts[0].package_id(),
        CANONICAL_PACKAGE_ID,
        "case=positive control package"
    );
    assert_eq!(
        control_facts[0].project().as_str(),
        PROJECT,
        "case=positive control project"
    );

    let duplicate = format!("{valid}{valid}");
    let scoped_mode = valid.replace("mode = \"pane\"", "mode = \"worker\"");
    let bad_id = valid.replace("0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f", "XYZ");
    let bad_package = valid.replace(CANONICAL_PACKAGE_ID, "not-a-package");
    let bad_project = valid.replace(PROJECT, "not-a-project");
    let nonempty_params = valid.replace("params = \"\"", "params = \"x\"");
    let too_long_params = valid.replace(
        "params = \"\"",
        &format!("params = \"{}\"", "p".repeat(1025)),
    );
    let mut too_many = String::new();
    for n in 0..=256_u32 {
        let iid = format!("{n:032x}");
        too_many.push_str(&valid.replace("0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f", &iid));
    }
    let cases: [(&str, Vec<u8>, &str); 10] = [
        (
            "garbage",
            vec![0xff_u8, 0x00, 0x13, 0x37],
            "instance_store.parse",
        ),
        ("empty", Vec::new(), "instance_store.parse"),
        (
            "not_toml",
            b"[[instances]\n".to_vec(),
            "instance_store.parse",
        ),
        ("bad_iid", bad_id.into_bytes(), "instance_store.invalid"),
        (
            "scoped_mode",
            scoped_mode.into_bytes(),
            "instance_store.invalid",
        ),
        (
            "bad_package",
            bad_package.into_bytes(),
            "instance_store.invalid",
        ),
        (
            "bad_project",
            bad_project.into_bytes(),
            "instance_store.invalid",
        ),
        (
            "nonempty_params",
            nonempty_params.into_bytes(),
            "instance_store.invalid",
        ),
        (
            "too_long_params",
            too_long_params.into_bytes(),
            "instance_store.invalid",
        ),
        (
            "duplicate_iid",
            duplicate.into_bytes(),
            "instance_store.invalid",
        ),
    ];
    for (name, bytes, code) in cases {
        let dir = tempfile::tempdir().expect("data dir");
        std::fs::write(dir.path().join(IDIR_STORE_FILE), bytes).expect("write");
        let error = InstanceStore::load(dir.path()).expect_err("case={name}");
        assert_eq!(error.code(), code, "case={name}");
    }
    for (name, bytes) in [
        ("too_many", too_many.into_bytes()),
        ("oversized", vec![b'#'; IDIR_STORE_MAX_BYTES + 1]),
    ] {
        let dir = tempfile::tempdir().expect("data dir");
        std::fs::write(dir.path().join(IDIR_STORE_FILE), bytes).expect("write");
        let error = InstanceStore::load(dir.path()).expect_err("case={name}");
        let want = if name == "oversized" {
            "instance_store.too_large"
        } else {
            "instance_store.invalid"
        };
        assert_eq!(error.code(), want, "case={name}");
    }
}

// IDR-3, IDR-11, IDR-12, WST-2, WST-3: the store is written atomically
// before the answer, follows adds and removals, and a failed write resets
// the action and leaves both the store and `/instances` unchanged.
#[test]
fn the_store_write_precedes_the_answer_and_tracks_lifecycle() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(recovery_runtime(dir.path(), os_entropy()), &built_in());
    world.until_provisioned(2);
    let first = world.create_ok(APP_ID);
    std::fs::read(dir.path().join(IDIR_STORE_FILE)).expect("store written");
    let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
    assert_eq!(facts.len(), 1, "case=store at answer time");
    assert_eq!(facts[0].iid(), &first, "case=fact iid");
    assert_eq!(facts[0].app_id(), APP_ID, "case=fact app");
    assert_eq!(
        facts[0].package_id(),
        CANONICAL_PACKAGE_ID,
        "case=fact package"
    );
    assert_eq!(facts[0].project().as_str(), PROJECT, "case=fact project");
    assert!(facts[0].params().is_empty(), "case=fact params");
    assert!(
        !std::fs::read_dir(dir.path())
            .expect("entries")
            .any(|entry| entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .contains(".tmp.")),
        "case=no temp file"
    );

    let second = world.create_ok(APP_ID);
    let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
    assert_eq!(facts.len(), 2, "case=second fact");
    assert!(
        facts.iter().any(|fact| fact.iid() == &second),
        "case=new iid"
    );
    assert_eq!(world.close(&second), InstanceCloseResponse::Ok);
    world.settle();
    let (_, facts) = InstanceStore::load(dir.path()).expect("store loads");
    assert_eq!(facts.len(), 1, "case=closed fact removed");
    assert_eq!(facts[0].iid(), &first, "case=first kept");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let before_store = std::fs::read(dir.path().join(IDIR_STORE_FILE)).expect("store");
        let before_directory = world
            .worker
            .runtime
            .host()
            .owner()
            .state("/instances")
            .cloned();
        let original = std::fs::metadata(dir.path()).expect("meta").permissions();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500))
            .expect("read-only");
        let create_request = InstanceCreateRequest {
            app: APP_ID.to_owned(),
            project: PROJECT.to_owned(),
        };
        let create_answer = world.call(METHOD_INSTANCE_CREATE, encode_canonical(&create_request));
        let close_request = InstanceCloseRequest {
            iid: first.as_str().to_owned(),
        };
        let close_answer = world.call(METHOD_INSTANCE_CLOSE, encode_canonical(&close_request));
        std::fs::set_permissions(dir.path(), original).expect("restore");
        assert_eq!(create_answer, None, "case=failed create write resets");
        assert_eq!(close_answer, None, "case=failed close write resets");
        assert_eq!(
            world.worker.phase(&first),
            Some(InstancePhase::Running),
            "case=failed close leaves instance running"
        );
        assert_eq!(
            std::fs::read(dir.path().join(IDIR_STORE_FILE)).expect("store"),
            before_store,
            "case=store unchanged"
        );
        assert_eq!(
            world
                .worker
                .runtime
                .host()
                .owner()
                .state("/instances")
                .cloned(),
            before_directory,
            "case=directory unchanged"
        );
    }
    drop(world.shutdown());
}

// IDR-1 bounds: CreationFact validation refuses non-directory values.
#[test]
fn creation_facts_enforce_idr_bounds() {
    let iid = InstanceId::new("0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f").expect("iid");
    let project = ProjectId::new(PROJECT).expect("project");
    let valid = CreationFact::try_new(
        iid.clone(),
        APP_ID.to_owned(),
        CANONICAL_PACKAGE_ID.to_owned(),
        lattice_app_package::InstanceMode::Pane,
        project.clone(),
        String::new(),
    );
    assert!(valid.is_ok(), "case=valid");
    let cases = [
        (
            "mode",
            CreationFact::try_new(
                iid.clone(),
                APP_ID.to_owned(),
                CANONICAL_PACKAGE_ID.to_owned(),
                lattice_app_package::InstanceMode::Worker,
                project.clone(),
                String::new(),
            )
            .is_err(),
        ),
        (
            "app",
            CreationFact::try_new(
                iid.clone(),
                "Bad App".to_owned(),
                CANONICAL_PACKAGE_ID.to_owned(),
                lattice_app_package::InstanceMode::Pane,
                project.clone(),
                String::new(),
            )
            .is_err(),
        ),
        (
            "package",
            CreationFact::try_new(
                iid.clone(),
                APP_ID.to_owned(),
                "not-a-package".to_owned(),
                lattice_app_package::InstanceMode::Pane,
                project.clone(),
                String::new(),
            )
            .is_err(),
        ),
        (
            "params_empty_only",
            CreationFact::try_new(
                iid.clone(),
                APP_ID.to_owned(),
                CANONICAL_PACKAGE_ID.to_owned(),
                InstanceMode::Pane,
                project.clone(),
                "x".to_owned(),
            )
            .is_err(),
        ),
        (
            "params_bound",
            CreationFact::try_new(
                iid,
                APP_ID.to_owned(),
                CANONICAL_PACKAGE_ID.to_owned(),
                InstanceMode::Pane,
                project,
                "p".repeat(1025),
            )
            .is_err(),
        ),
    ];
    for (name, rejected) in cases {
        assert!(rejected, "case={name}");
    }
}
