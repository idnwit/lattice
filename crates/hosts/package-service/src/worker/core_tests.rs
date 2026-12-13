//! Event-sequence tests of the worker provisioning core.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use lattice_app_package::{
    GetRequest, GetResponse, InstanceMode, InventoryRequest, InventoryResponse, Manifest,
    PKG_FETCH_DEADLINE, Package, PackageError, PackageId, PkgError, Runner,
};
use lattice_link_contract::NodeId;
use lattice_package_cache::{CacheError, Installed, MemoryStore, PackageCache};
use lattice_rpc::RpcError;

use super::core::{Fetch, FetchOutcome, WorkerPackages};
use crate::error::FetchError;

fn deck(seed: u8) -> NodeId {
    NodeId::from_bytes([seed; 32])
}

/// Canonical bytes of a distinct valid package.
fn package(n: usize) -> (PackageId, Vec<u8>) {
    let manifest = Manifest::try_new(
        "dev.lattice.fixture".to_owned(),
        &format!("0.{n}.0"),
        "lattice:app@1.0.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
    )
    .expect("valid manifest");
    let bytes = Package::try_new(manifest, Some(b"runner".to_vec()), n.to_le_bytes().to_vec())
        .expect("valid package")
        .encode();
    (PackageId::of_bytes(&bytes), bytes)
}

fn ids(packages: &[(PackageId, Vec<u8>)]) -> Vec<PackageId> {
    packages.iter().map(|(id, _)| *id).collect()
}

fn worker_with(cached: &[(PackageId, Vec<u8>)]) -> WorkerPackages<MemoryStore> {
    let (mut cache, _) = PackageCache::open(MemoryStore::new()).expect("open");
    for (id, bytes) in cached {
        cache.install(id, bytes).expect("install");
    }
    WorkerPackages::new(cache)
}

/// Answers every fetch from `served` until none is left; returns the
/// requested ids in order.
fn drain(
    core: &mut WorkerPackages<MemoryStore>,
    served: &BTreeMap<PackageId, Vec<u8>>,
) -> Vec<Fetch> {
    let now = Instant::now();
    let mut fetches = Vec::new();
    while let Some(fetch) = core.next_fetch(now) {
        assert_eq!(core.next_fetch(now), None, "case=one-in-flight");
        let bytes = served
            .get(&fetch.id())
            .cloned()
            .ok_or(FetchError::Rejected(PkgError::UnknownPackage));
        drop(core.fetched(fetch, bytes));
        fetches.push(fetch);
    }
    fetches
}

fn served(packages: &[(PackageId, Vec<u8>)]) -> BTreeMap<PackageId, Vec<u8>> {
    packages.iter().cloned().collect()
}

fn get(core: &mut WorkerPackages<MemoryStore>, id: &PackageId) -> GetResponse {
    core.get(&GetRequest::of(id))
}

#[test]
fn accepted_inventory_becomes_the_desired_inventory() {
    let packages = [package(1), package(2)];
    let mut core = worker_with(&[]);
    let answer = core.inventory(deck(1), &InventoryRequest::of(&ids(&packages)));
    assert_eq!(answer, InventoryResponse::Ok, "case=ok");
    let want: BTreeSet<PackageId> = ids(&packages).into_iter().collect();
    assert_eq!(core.desired(), &want, "case=desired");
    assert_eq!(core.source(), Some(deck(1)), "case=source");
}

#[test]
fn the_latest_inventory_replaces_the_desired_inventory() {
    let (a, b) = (package(1), package(2));
    let mut core = worker_with(&[]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0]));
    core.inventory(deck(2), &InventoryRequest::of(&[b.0]));
    assert_eq!(core.desired(), &BTreeSet::from([b.0]), "case=desired");
    let fetches = drain(&mut core, &served(&[a, b.clone()]));
    let want = [(deck(2), b.0)];
    let got: Vec<_> = fetches.iter().map(|f| (f.source(), f.id())).collect();
    assert_eq!(got, want, "case=fetch-from-latest-source");
}

#[test]
fn rejected_inventories_leave_the_desired_inventory_unchanged() {
    let first = package(0);
    let cached: Vec<_> = (1..=1000).map(package).collect();
    let mut core = worker_with(&cached);
    core.inventory(deck(1), &InventoryRequest::of(&[first.0]));
    let mut bad_id = InventoryRequest::of(&[first.0]);
    bad_id.packages.push("not-an-id".to_owned());
    let over = InventoryRequest::of(&ids(&cached)[..257]);
    let full: Vec<PackageId> = (1001..1026).map(|n| package(n).0).collect();
    let cases = [
        ("invalid-id", bad_id, PkgError::InvalidRequest),
        ("over-bound", over, PkgError::InvalidRequest),
        (
            "cache-full",
            InventoryRequest::of(&full),
            PkgError::CacheFull,
        ),
    ];
    for (name, request, want) in cases {
        let answer = core.inventory(deck(2), &request);
        assert_eq!(answer, InventoryResponse::Error(want), "case={name}");
        assert_eq!(core.desired(), &BTreeSet::from([first.0]), "case={name}");
        assert_eq!(core.source(), Some(deck(1)), "case={name}-source");
    }
}

#[test]
fn only_missing_packages_are_fetched() {
    let now = Instant::now();
    let packages = [package(1), package(2), package(3)];
    let mut core = worker_with(&packages[..1]);
    core.inventory(deck(1), &InventoryRequest::of(&ids(&packages)));
    let fetched: BTreeSet<PackageId> = drain(&mut core, &served(&packages))
        .iter()
        .map(Fetch::id)
        .collect();
    let want: BTreeSet<PackageId> = ids(&packages[1..]).into_iter().collect();
    assert_eq!(fetched, want, "case=missing-only");
    assert_eq!(core.cache().len(), 3, "case=all-cached");

    core.inventory(deck(1), &InventoryRequest::of(&ids(&packages)));
    assert_eq!(
        core.next_fetch(now),
        None,
        "case=second-offer-fetches-nothing"
    );
}

#[test]
fn verified_bytes_install_and_corrupt_bytes_are_refused() {
    let now = Instant::now();
    let (a, b) = (package(1), package(2));
    let mut core = worker_with(&[]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0, b.0]));
    let mut outcomes = Vec::new();
    while let Some(fetch) = core.next_fetch(now) {
        let mut bytes = served(&[a.clone(), b.clone()])[&fetch.id()].clone();
        if fetch.id() == b.0 {
            bytes[0] ^= 1;
        }
        outcomes.push((fetch.id(), core.fetched(fetch, Ok(bytes))));
    }
    for (id, outcome) in outcomes {
        if id == a.0 {
            assert!(
                matches!(outcome, FetchOutcome::Installed(Installed::New)),
                "case=valid got={outcome:?}"
            );
        } else {
            assert!(
                matches!(
                    outcome,
                    FetchOutcome::Refused(CacheError::Invalid(PackageError::HashMismatch))
                ),
                "case=corrupt got={outcome:?}"
            );
        }
    }
    assert!(core.cache().get(&a.0).is_some(), "case=valid-cached");
    assert!(core.cache().get(&b.0).is_none(), "case=corrupt-not-cached");
    assert_eq!(core.cache().len(), 1, "case=cache-unchanged-by-corrupt");
}

#[test]
fn bytes_for_a_package_a_newer_inventory_dropped_are_discarded() {
    let now = Instant::now();
    let (a, b, c) = (package(1), package(2), package(3));
    let mut core = worker_with(&[]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0, b.0]));
    let in_flight = core.next_fetch(now).expect("first fetch");
    core.inventory(deck(1), &InventoryRequest::of(&[c.0]));
    assert_eq!(core.next_fetch(now), None, "case=one-in-flight");
    let bytes = served(&[a.clone(), b.clone()])[&in_flight.id()].clone();
    let outcome = core.fetched(in_flight, Ok(bytes));
    assert!(
        matches!(outcome, FetchOutcome::Stale),
        "case=stale got={outcome:?}"
    );
    assert!(core.cache().is_empty(), "case=nothing-installed");
    let rest: Vec<PackageId> = drain(&mut core, &served(&[a, b, c.clone()]))
        .iter()
        .map(Fetch::id)
        .collect();
    assert_eq!(rest, [c.0], "case=queue-replanned");
}

#[test]
fn a_failed_fetch_leaves_the_package_unavailable() {
    let now = Instant::now();
    let a = package(1);
    let mut core = worker_with(&[]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0]));
    let fetch = core.next_fetch(now).expect("fetch");
    let failure = FetchError::Rpc(RpcError::MissingResponse);
    let outcome = core.fetched(fetch, Err(failure));
    assert!(matches!(outcome, FetchOutcome::Failed(_)), "case=failed");
    assert!(core.cache().is_empty(), "case=unavailable");
    // Retry timing is an open PKR question: a failure in the same inventory
    // waits for the next offer; a re-offer while in flight retries (PKR-18).
    assert_eq!(core.next_fetch(now), None, "case=no-retry");
    core.inventory(deck(1), &InventoryRequest::of(&[a.0]));
    assert_eq!(
        core.next_fetch(now).map(|f| f.id()),
        Some(a.0),
        "case=next-offer"
    );
}

#[test]
fn get_serves_only_cached_packages_that_are_desired_or_selected() {
    let (a, b, c) = (package(1), package(2), package(3));
    let mut core = worker_with(&[a.clone(), b.clone()]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0, c.0]));
    core.set_selected(BTreeSet::from([b.0]));
    let unknown = GetResponse::Error(PkgError::UnknownPackage);
    let cases = [
        ("desired-cached", a.0, GetResponse::Ok(a.1.clone())),
        ("selected-cached", b.0, GetResponse::Ok(b.1.clone())),
        ("desired-missing", c.0, unknown.clone()),
        ("unknown", package(4).0, unknown.clone()),
    ];
    for (name, id, want) in cases {
        assert_eq!(get(&mut core, &id), want, "case={name}");
    }
    core.set_selected(BTreeSet::new());
    assert_eq!(get(&mut core, &b.0), unknown, "case=deselected");
}

#[test]
fn get_never_makes_a_package_desired() {
    let now = Instant::now();
    let (a, b) = (package(1), package(2));
    let mut core = worker_with(&[a.clone(), b.clone()]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0]));
    core.set_selected(BTreeSet::from([b.0]));
    assert_eq!(get(&mut core, &b.0), GetResponse::Ok(b.1), "case=served");
    assert_eq!(core.desired(), &BTreeSet::from([a.0]), "case=desired-kept");
    assert_eq!(core.next_fetch(now), None, "case=no-fetch");
}

#[test]
fn get_with_an_invalid_id_is_an_invalid_request() {
    let mut core = worker_with(&[]);
    let request = GetRequest {
        id: "ZZ".to_owned(),
    };
    let answer = core.get(&request);
    assert_eq!(answer, GetResponse::Error(PkgError::InvalidRequest));
}

// PKR-17: an unanswered fetch fails at its deadline and the next proceeds.
#[test]
fn an_unanswered_fetch_fails_at_the_deadline_and_the_next_proceeds() {
    let now = Instant::now();
    let (a, b) = (package(1), package(2));
    let mut core = worker_with(&[]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0, b.0]));
    let first = core.next_fetch(now).expect("first");
    assert_eq!(
        core.deadline(),
        Some(now + PKG_FETCH_DEADLINE),
        "case=deadline"
    );
    let early = now + PKG_FETCH_DEADLINE - Duration::from_millis(1);
    assert!(core.expire(early).is_none(), "case=early");
    assert_eq!(core.next_fetch(early), None, "case=still-in-flight");
    let due = now + PKG_FETCH_DEADLINE;
    let expired = core.expire(due);
    assert!(
        matches!(expired, Some((id, FetchOutcome::Failed(FetchError::Deadline))) if id == first.id()),
        "case=expired got={expired:?}"
    );
    let next = core.next_fetch(due).expect("next");
    assert_ne!(next.id(), first.id(), "case=next-package");
    // The late answer of the expired fetch never frees the next one.
    drop(core.fetched(first, Err(FetchError::Abandoned)));
    assert_eq!(core.next_fetch(due), None, "case=late-result-keeps-slot");
    assert_eq!(
        core.deadline(),
        Some(due + PKG_FETCH_DEADLINE),
        "case=next-deadline"
    );
}

// PKR-18: a package re-offered while in flight is fetched again on failure.
#[test]
fn a_reoffered_package_is_fetched_again_after_its_fetch_fails() {
    let now = Instant::now();
    let (a, b) = (package(1), package(2));
    let mut core = worker_with(&[]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0]));
    let first = core.next_fetch(now).expect("first");
    core.inventory(deck(2), &InventoryRequest::of(&[a.0, b.0]));
    drop(core.fetched(first, Err(FetchError::Abandoned)));
    let mut refetched = Vec::new();
    while let Some(fetch) = core.next_fetch(now) {
        refetched.push((fetch.source(), fetch.id()));
        drop(core.fetched(fetch, Err(FetchError::Abandoned)));
    }
    let mut want = vec![(deck(2), a.0), (deck(2), b.0)];
    want.sort();
    refetched.sort();
    assert_eq!(refetched, want, "case=refetched-once");
}

// PKR-18 also through the deadline path.
#[test]
fn a_reoffered_package_is_fetched_again_after_its_deadline() {
    let now = Instant::now();
    let a = package(1);
    let mut core = worker_with(&[]);
    core.inventory(deck(1), &InventoryRequest::of(&[a.0]));
    assert!(core.next_fetch(now).is_some(), "case=first");
    core.inventory(deck(1), &InventoryRequest::of(&[a.0]));
    drop(core.expire(now + PKG_FETCH_DEADLINE));
    let again = core
        .next_fetch(now + PKG_FETCH_DEADLINE)
        .map(|fetch| fetch.id());
    assert_eq!(again, Some(a.0), "case=refetched");
}
