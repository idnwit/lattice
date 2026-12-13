//! A restarted worker runtime is a fresh owner lifetime: every stream it
//! serves draws a fresh incarnation (SP-64, SP-73, SP-88, LD-14), so a
//! deck replica of `/instances` sees a reset rather than a resume.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use common::{World, built_in, runtime_with_entropy};
use lattice_app_service::Entropy;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sync_channel::{ReplicaLink, open_replica_channel};
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_workspace::{INSTANCES_STREAM, instances_registry_v1};
use tokio::sync::oneshot;

/// A random source filling every byte with `byte`: two lifetimes of one
/// worker see different values, as a real random source does.
fn filled(byte: u8) -> Entropy {
    Box::new(move |out: &mut [u8]| {
        out.fill(byte);
        true
    })
}

/// The `/instances` incarnation a fresh deck replica confirms against a
/// runtime drawing from `entropy`.
fn instances_incarnation(entropy: Entropy) -> u64 {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let mut world = World::connect(runtime_with_entropy(cache, entropy), &built_in());
    let mut replica = Replica::new(ReplicaConfig {
        stream: INSTANCES_STREAM.to_owned(),
        schema_version: 1,
        registry: instances_registry_v1(),
    })
    .expect("replica");
    let (link_tx, mut link_rx) = oneshot::channel::<ReplicaLink>();
    let rpc = world.deck_rpc();
    world.deck_tasks.push(Box::pin(async move {
        let (driver, link) = open_replica_channel(&rpc).await.expect("open");
        drop(link_tx.send(link));
        drop(driver.serve().await);
    }));
    let mut link = None;
    for _ in 0..common::MAX_STEPS {
        world.step();
        if link.is_none() {
            link = link_rx.try_recv().ok();
        }
        if let Some(link) = link.as_mut() {
            link.pump(&mut replica);
        }
        if replica.phase() == Phase::Live {
            return replica.incarnation();
        }
    }
    panic!("case=instances replica never went live");
}

#[test]
fn a_restarted_runtime_serves_instances_under_a_fresh_incarnation() {
    let first = instances_incarnation(filled(0x11));
    let second = instances_incarnation(filled(0x22));
    assert_ne!(first, second, "case=SP-73 incarnation never reused");
}
