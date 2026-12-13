//! R5 exit checks 1 and 4 end to end: a deck session against the worker
//! runtime over `lattice-reliable-memory`. The deck offers the committed
//! demo and sample packages; the worker provisions both, reconciles the
//! worker-mode demo, and creates the pane-mode sample through
//! `instance.create` only (ROADMAP R5).
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use common::{World, built_in, demo_iid, press, runtime, workspace};
use lattice_app_host::{HostAction, InstancePhase, StopReason};
use lattice_app_package::PackageId;
use lattice_deck_model::PlacementContent;
use lattice_demo_common::{KEY_COUNT as DEMO_COUNT, KEY_INCREMENT};
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sample_package::{APP_ID, CANONICAL_PACKAGE_ID, KEY_BUMP, KEY_COUNT};
use lattice_wasm_runtime::{IntentResult, decode_intent_result};
use lattice_workspace::{InstanceCloseResponse, instance_state_stream_name};

fn memory_world() -> World<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    World::connect(runtime(cache), &built_in())
}

/// Provisions both packages and waits until the demo singleton runs.
fn provisioned() -> World<MemoryStore> {
    let mut world = memory_world();
    world.until_provisioned(2);
    world.until("demo-running", |world| {
        world.worker.phase(&demo_iid()) == Some(InstancePhase::Running)
    });
    world
}

// IM-15, IM-34, PP-12: the demo starts through provisioning and
// reconciliation alone, at its ID-36 singleton iid, on its canonical package.
#[test]
fn provisioning_reconciles_the_demo_singleton_on_its_canonical_package() {
    let mut world = provisioned();
    let status = world
        .worker
        .runtime
        .host()
        .instance_status(demo_iid().as_str())
        .expect("demo instance");
    assert_eq!(
        status.package_id,
        lattice_demo_package::CANONICAL_PACKAGE_ID,
        "case=canonical-package"
    );
    assert_eq!(world.worker.fetches, 2, "case=both-packages-fetched");

    world
        .deck
        .ingest_workspace(&workspace(&[&demo_iid()]))
        .expect("workspace");
    world.until("demo-count-0", |world| {
        world.text(0, DEMO_COUNT).as_deref() == Some("Count: 0")
    });
    world
        .deck
        .input(press(&demo_iid(), KEY_INCREMENT))
        .expect("press");
    world.until("demo-count-1", |world| {
        world.text(0, DEMO_COUNT).as_deref() == Some("Count: 1")
    });
}

// R5 exit check 1: create, render, input, and close of the pane sample.
#[test]
fn sample_pane_instance_creates_renders_handles_input_and_closes() {
    let mut world = provisioned();
    let iid = world.create_ok(APP_ID);
    assert_eq!(world.worker.phase(&iid), Some(InstancePhase::Running));
    let status = world
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("sample instance");
    assert_eq!(status.package_id, CANONICAL_PACKAGE_ID, "case=package");

    // IR-12: creation places nothing; the deck places it itself.
    let drivers_before = world.worker.drivers.len();
    world
        .deck
        .ingest_workspace(&workspace(&[&iid]))
        .expect("workspace");
    world.until("sample-count-0", |world| {
        world.text(0, KEY_COUNT).as_deref() == Some("Count: 0")
    });
    assert!(world.deck.is_attached(&iid), "case=attached");
    assert!(
        world.worker.drivers.len() > drivers_before,
        "case=state-driver-runs"
    );

    // Input -> IntentResult::ok -> replica update -> re-render.
    let ok = world.intent(APP_ID, &iid, "bump").expect("bump answers");
    assert_eq!(decode_intent_result(&ok), Ok(IntentResult::Ok), "case=ok");
    world.until("sample-count-1", |world| {
        world.text(0, KEY_COUNT).as_deref() == Some("Count: 1")
    });
    world.deck.input(press(&iid, KEY_BUMP)).expect("press");
    world.until("sample-count-2", |world| {
        world.text(0, KEY_COUNT).as_deref() == Some("Count: 2")
    });

    // IR-16, IR-17, ID-5, SP-104: the record goes, the stream retires, and
    // the state drivers on both ends finish.
    assert_eq!(world.close(&iid), InstanceCloseResponse::Ok, "case=close");
    world.until("record-removed", |world| !world.worker.has_record(&iid));
    let stream = instance_state_stream_name(&iid);
    assert!(
        world.worker.runtime.host().owner().state(&stream).is_none(),
        "case=stream-retired"
    );
    world.until("drivers-finish", |world| {
        world.worker.drivers.len() == drivers_before && !world.deck.is_attached(&iid)
    });
    world.until("placement-absent", |world| {
        world.content(0) == PlacementContent::AbsentInstance
    });
    // IR-18 does not apply after removal: a retried close is unknown.
    assert!(
        matches!(world.close(&iid), InstanceCloseResponse::Error(_)),
        "case=retried-close"
    );
    // The demo keeps running on the same worker.
    assert_eq!(
        world.worker.phase(&demo_iid()),
        Some(InstancePhase::Running)
    );
}

// IR-11, IM-7: instances of one pane app coexist and stay independent.
#[test]
fn two_sample_instances_coexist_with_independent_state() {
    let mut world = provisioned();
    let first = world.create_ok(APP_ID);
    let second = world.create_ok(APP_ID);
    assert_ne!(first, second, "case=distinct-iids");
    world
        .deck
        .ingest_workspace(&workspace(&[&first, &second]))
        .expect("workspace");
    world.until("both-render", |world| {
        world.text(0, KEY_COUNT).is_some() && world.text(1, KEY_COUNT).is_some()
    });
    world.deck.input(press(&first, KEY_BUMP)).expect("press");
    world.until("first-bumped", |world| {
        world.text(0, KEY_COUNT).as_deref() == Some("Count: 1")
            && world.text(1, KEY_COUNT).as_deref() == Some("Count: 0")
    });
    let canonical = PackageId::parse(CANONICAL_PACKAGE_ID).expect("id");
    assert!(
        world
            .worker
            .runtime
            .packages()
            .desired()
            .contains(&canonical),
        "case=desired"
    );
}

// IM-12: closing the last placement of a pane instance closes it. R5 has
// no worker-side `/workspace`, so the test plays the owner that observes
// the placement removal; R6 drives it from `workspace.placement.detach`.
#[test]
fn closing_the_last_sample_placement_stops_the_sample_and_keeps_its_package() {
    let mut world = provisioned();
    let iid = world.create_ok(APP_ID);
    let drivers_before = world.worker.drivers.len();
    world
        .deck
        .ingest_workspace(&workspace(&[&iid]))
        .expect("workspace");
    world.until("sample-renders", |world| {
        world.text(0, KEY_COUNT).as_deref() == Some("Count: 0")
    });
    assert!(world.worker.drivers.len() > drivers_before, "case=driver");

    // The deck's placement goes away, then the worker learns it was the last.
    world
        .deck
        .ingest_workspace(&workspace(&[]))
        .expect("empty workspace");
    // IM-22: a scoped instance never closes with a placement.
    assert_eq!(
        world.worker.runtime.last_placement_closed(&demo_iid()),
        None,
        "case=scoped-untouched"
    );
    assert_eq!(
        world.worker.runtime.last_placement_closed(&iid),
        Some(HostAction::Stop {
            iid: iid.clone(),
            reason: StopReason::LastPlacementClosed,
        }),
        "case=stop"
    );
    world.until("record-removed", |world| !world.worker.has_record(&iid));
    assert!(
        world
            .worker
            .runtime
            .host()
            .owner()
            .state(&instance_state_stream_name(&iid))
            .is_none(),
        "case=stream-retired"
    );
    world.until("drivers-finish", |world| {
        world.worker.drivers.len() == drivers_before && !world.deck.is_attached(&iid)
    });
    // PP-21: the package stays desired and cached; a new instance runs on it.
    let canonical = PackageId::parse(CANONICAL_PACKAGE_ID).expect("id");
    let packages = world.worker.runtime.packages();
    assert!(packages.desired().contains(&canonical), "case=desired");
    assert!(packages.cache().get(&canonical).is_some(), "case=cached");
    let again = world.create_ok(APP_ID);
    assert_eq!(world.worker.phase(&again), Some(InstancePhase::Running));
    assert_eq!(
        world.worker.phase(&demo_iid()),
        Some(InstancePhase::Running)
    );
}
