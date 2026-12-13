//! R5 exit check 2 end to end: a crashing sample instance cannot crash the
//! worker, the deck, or the demo on the same worker. A trapping intent ends
//! the sample `failed` after `MAX_CONSECUTIVE_RUNNER_FAILURES` (WR-55); a
//! viewer trap fails only its placement (WR-49).
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use common::{World, built_in, demo_iid, press, runtime, workspace};
use lattice_app_host::InstancePhase;
use lattice_deck_model::PlacementContent;
use lattice_demo_common::{KEY_COUNT as DEMO_COUNT, KEY_INCREMENT};
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sample_package::{
    ACTION_ARM_GROW, ACTION_ARM_LOOP, ACTION_ARM_PANIC, ACTION_ARM_VIEWER, ACTION_BUMP,
    ACTION_CRASH, APP_ID, KEY_COUNT,
};
use lattice_wasm_runtime::{IntentResult, MAX_CONSECUTIVE_RUNNER_FAILURES, decode_intent_result};
use lattice_workspace::InstanceId;

/// Placement indexes of the fixture tab.
const DEMO: usize = 0;
const SAMPLE: usize = 1;

/// A provisioned world with the demo and one sample instance placed and
/// rendered; returns the sample iid.
fn placed() -> (World<MemoryStore>, InstanceId) {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let mut world = World::connect(runtime(cache), &built_in());
    world.until_provisioned(2);
    world.until("demo-running", |world| {
        world.worker.phase(&demo_iid()) == Some(InstancePhase::Running)
    });
    let sample = world.create_ok(APP_ID);
    world
        .deck
        .ingest_workspace(&workspace(&[&demo_iid(), &sample]))
        .expect("workspace");
    world.until("both-render", |world| {
        world.text(DEMO, DEMO_COUNT).as_deref() == Some("Count: 0")
            && world.text(SAMPLE, KEY_COUNT).as_deref() == Some("Count: 0")
    });
    (world, sample)
}

fn ok(world: &mut World<MemoryStore>, iid: &InstanceId, action: &str) {
    let answer = world.intent(APP_ID, iid, action).expect("intent answers");
    assert_eq!(
        decode_intent_result(&answer),
        Ok(IntentResult::Ok),
        "case={action}"
    );
}

/// The demo still answers and re-renders after the sample misbehaved.
fn demo_still_answers(world: &mut World<MemoryStore>, case: &str) {
    world
        .deck
        .input(press(&demo_iid(), KEY_INCREMENT))
        .expect("press");
    world.until(case, |world| {
        world.text(DEMO, DEMO_COUNT).as_deref() == Some("Count: 1")
    });
    assert_eq!(
        world.worker.phase(&demo_iid()),
        Some(InstancePhase::Running),
        "case={case}"
    );
}

fn trapping_intent_fails_only_the_sample(arm: &str) {
    let (mut world, sample) = placed();
    ok(&mut world, &sample, arm);
    // The crash intent and every recovery `load` fail with one class.
    assert_eq!(
        world.intent(APP_ID, &sample, ACTION_CRASH),
        None,
        "case={arm} crash resets"
    );
    let status = world
        .worker
        .runtime
        .host()
        .instance_status(sample.as_str())
        .expect("sample instance");
    assert_eq!(status.phase, InstancePhase::Failed, "case={arm}");
    assert_eq!(
        status.failure_count, MAX_CONSECUTIVE_RUNNER_FAILURES,
        "case={arm} WR-55 budget"
    );
    assert!(!status.has_live_runner, "case={arm}");
    world.until("deck-shows-failed", |world| {
        matches!(
            world.content(SAMPLE),
            PlacementContent::FailedInstance { .. }
        )
    });
    assert_eq!(
        world.intent(APP_ID, &sample, ACTION_BUMP),
        None,
        "case={arm} a failed instance refuses intents"
    );
    demo_still_answers(&mut world, arm);
}

#[test]
fn a_panicking_sample_intent_fails_only_the_sample() {
    trapping_intent_fails_only_the_sample(ACTION_ARM_PANIC);
}

#[test]
fn a_looping_sample_intent_fails_only_the_sample() {
    trapping_intent_fails_only_the_sample(ACTION_ARM_LOOP);
}

#[test]
fn a_sample_intent_growing_past_the_memory_cap_fails_only_the_sample() {
    trapping_intent_fails_only_the_sample(ACTION_ARM_GROW);
}

// WR-49: a viewer render trap shows the failed placeholder for the sample
// placement only; its runner and the demo keep running.
#[test]
fn a_sample_viewer_trap_fails_only_its_placement() {
    let (mut world, sample) = placed();
    ok(&mut world, &sample, ACTION_ARM_VIEWER);
    world.until("viewer-failed", |world| {
        matches!(world.content(SAMPLE), PlacementContent::Unavailable { .. })
    });
    ok(&mut world, &sample, ACTION_BUMP);
    assert_eq!(
        world.worker.phase(&sample),
        Some(InstancePhase::Running),
        "case=runner-live"
    );
    demo_still_answers(&mut world, "viewer");
    assert!(
        matches!(world.content(SAMPLE), PlacementContent::Unavailable { .. }),
        "case=placeholder-kept"
    );
}
