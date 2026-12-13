//! The worker `/workspace` owner through the runtime (R6.8): project-bound
//! sessions, attach validation against `/instances` and the project set,
//! the last-placement close of IM-12, and a deck replica of the stream.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::collections::BTreeSet;

use common::{PROJECT, World, built_in, demo_iid, runtime};
use lattice_app_host::{InstancePhase, ProjectId};
use lattice_app_package::PackageId;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sample_package::{APP_ID, CANONICAL_PACKAGE_ID, KEY_COUNT};
use lattice_sync_channel::{ReplicaLink, open_replica_channel};
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_workspace::{
    InstanceCreateResponse, InstanceId, METHOD_PLACEMENT_ATTACH, METHOD_PLACEMENT_DETACH,
    METHOD_SESSION_CREATE, METHOD_TAB_CREATE, PlacementAttachRequest, PlacementAttachResponse,
    PlacementDetachRequest, PlacementDetachResponse, SessionCreateRequest, SessionCreateResponse,
    TabCreateRequest, TabCreateResponse, WORKSPACE_STREAM, WorkspaceError, decode_canonical,
    encode_canonical, instance_state_stream_name, workspace_registry_v1,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::oneshot;

/// A second project of the worker's set.
const OTHER_PROJECT: &str = "6b6b6b6b6b6b6b6b6b6b6b6b6b6b6b6b";
/// A valid project id the worker does not know.
const ABSENT_PROJECT: &str = "7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c";

/// Both packages provisioned, the demo running, and two known projects.
fn provisioned() -> World<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let mut runtime = runtime(cache);
    runtime.set_projects(BTreeSet::from([
        ProjectId::new(PROJECT).expect("project"),
        ProjectId::new(OTHER_PROJECT).expect("project"),
    ]));
    let mut world = World::connect(runtime, &built_in());
    world.until_provisioned(2);
    world.until("demo-running", |world| {
        world.worker.phase(&demo_iid()) == Some(InstancePhase::Running)
    });
    world
}

/// One workspace call stepped to its decoded answer.
fn call<Q: Serialize, A: DeserializeOwned + Serialize>(
    world: &mut World<MemoryStore>,
    method: &str,
    request: &Q,
) -> A {
    let bytes = world
        .call(method, encode_canonical(request))
        .unwrap_or_else(|| panic!("case={method} answers"));
    decode_canonical(&bytes).expect("canonical answer")
}

fn session(world: &mut World<MemoryStore>, project: &str) -> SessionCreateResponse {
    let request = SessionCreateRequest {
        project: project.to_owned(),
        title: "Build".to_owned(),
    };
    call(world, METHOD_SESSION_CREATE, &request)
}

fn tab(world: &mut World<MemoryStore>, project: &str) -> String {
    let SessionCreateResponse::Ok(session) = session(world, project) else {
        panic!("session refused");
    };
    let request = TabCreateRequest {
        session,
        title: "Main".to_owned(),
    };
    match call(world, METHOD_TAB_CREATE, &request) {
        TabCreateResponse::Ok(tab) => tab,
        TabCreateResponse::Error(error) => panic!("tab refused: {error:?}"),
    }
}

fn attach(world: &mut World<MemoryStore>, tab: &str, iid: &InstanceId) -> PlacementAttachResponse {
    let request = PlacementAttachRequest {
        tab: tab.to_owned(),
        instance: iid.as_str().to_owned(),
    };
    call(world, METHOD_PLACEMENT_ATTACH, &request)
}

fn attach_ok(world: &mut World<MemoryStore>, tab: &str, iid: &InstanceId) -> String {
    match attach(world, tab, iid) {
        PlacementAttachResponse::Ok(placement) => placement,
        PlacementAttachResponse::Error(error) => panic!("attach refused: {error:?}"),
    }
}

fn detach(world: &mut World<MemoryStore>, placement: &str) -> PlacementDetachResponse {
    let request = PlacementDetachRequest {
        placement: placement.to_owned(),
    };
    call(world, METHOD_PLACEMENT_DETACH, &request)
}

fn sample_in(world: &mut World<MemoryStore>, project: &str) -> InstanceId {
    match world.create_in(APP_ID, project) {
        InstanceCreateResponse::Ok(iid) => InstanceId::new(&iid).expect("ID-25 iid"),
        InstanceCreateResponse::Error(error) => panic!("create refused: {error:?}"),
    }
}

// WSPC-36, WSR-15: a session binds a project of the worker's set.
#[test]
fn session_create_binds_a_known_project_and_refuses_an_unknown_one() {
    let mut world = provisioned();
    assert!(matches!(
        session(&mut world, PROJECT),
        SessionCreateResponse::Ok(_)
    ));
    assert_eq!(
        session(&mut world, ABSENT_PROJECT),
        SessionCreateResponse::Error(WorkspaceError::UnknownProject)
    );
    assert_eq!(
        session(&mut world, "not-a-project"),
        SessionCreateResponse::Error(WorkspaceError::UnknownProject)
    );
}

// WSPC-39, WSR-22: a pane instance attaches only in its own project's
// sessions; a scoped instance attaches anywhere.
#[test]
fn attach_refuses_a_pane_instance_of_another_project() {
    let mut world = provisioned();
    let other = sample_in(&mut world, OTHER_PROJECT);
    let tab = tab(&mut world, PROJECT);
    assert_eq!(
        attach(&mut world, &tab, &other),
        PlacementAttachResponse::Error(WorkspaceError::ProjectMismatch)
    );
    let own = sample_in(&mut world, PROJECT);
    attach_ok(&mut world, &tab, &own);
    attach_ok(&mut world, &tab, &demo_iid());
    assert_eq!(
        attach(&mut world, &tab, &own),
        PlacementAttachResponse::Error(WorkspaceError::DuplicateAttachment)
    );
}

/// Feeds the worker's committed `/workspace` to the deck model.
fn show_worker_workspace(world: &mut World<MemoryStore>) {
    let root = world
        .worker
        .runtime
        .host()
        .owner()
        .state(WORKSPACE_STREAM)
        .cloned()
        .expect("/workspace registered");
    world.deck.ingest_workspace(&root).expect("valid workspace");
}

// WSPC-14, IM-12: detaching the last placement of a pane instance closes
// it; its record and state stream retire, its viewer drivers finish, and
// its package stays (PP-21). The detach is the only IM-12 trigger.
#[test]
fn detaching_the_last_placement_stops_the_pane_instance() {
    let mut world = provisioned();
    let iid = sample_in(&mut world, PROJECT);
    let drivers_before = world.worker.drivers.len();
    let first = tab(&mut world, PROJECT);
    let second = tab(&mut world, PROJECT);
    let a = attach_ok(&mut world, &first, &iid);
    let b = attach_ok(&mut world, &second, &iid);
    show_worker_workspace(&mut world);
    world.until("sample-renders", |world| {
        world.text(0, KEY_COUNT).as_deref() == Some("Count: 0")
    });
    assert!(world.worker.drivers.len() > drivers_before, "case=driver");

    assert_eq!(detach(&mut world, &a), PlacementDetachResponse::Ok);
    world.settle();
    assert_eq!(
        world.worker.phase(&iid),
        Some(InstancePhase::Running),
        "case=other-placement-keeps-it"
    );

    assert_eq!(detach(&mut world, &b), PlacementDetachResponse::Ok);
    world.until("record-removed", |world| !world.worker.has_record(&iid));
    let host = world.worker.runtime.host();
    assert!(
        host.owner()
            .state(&instance_state_stream_name(&iid))
            .is_none(),
        "case=stream-retired"
    );
    show_worker_workspace(&mut world);
    world.until("drivers-finish", |world| {
        world.worker.drivers.len() == drivers_before && !world.deck.is_attached(&iid)
    });
    assert_eq!(
        detach(&mut world, &b),
        PlacementDetachResponse::Error(WorkspaceError::UnknownPlacement)
    );
    // PP-21: the package stays desired and cached; a new instance runs.
    let canonical = PackageId::parse(CANONICAL_PACKAGE_ID).expect("id");
    let packages = world.worker.runtime.packages();
    assert!(packages.desired().contains(&canonical), "case=desired");
    assert!(packages.cache().get(&canonical).is_some(), "case=cached");
    let again = sample_in(&mut world, PROJECT);
    assert_eq!(world.worker.phase(&again), Some(InstancePhase::Running));
}

// IM-22: a scoped instance loses only the placement.
#[test]
fn detaching_a_scoped_instance_keeps_it_running() {
    let mut world = provisioned();
    let tab = tab(&mut world, PROJECT);
    let placement = attach_ok(&mut world, &tab, &demo_iid());
    assert_eq!(detach(&mut world, &placement), PlacementDetachResponse::Ok);
    world.settle();
    assert_eq!(
        world.worker.phase(&demo_iid()),
        Some(InstancePhase::Running)
    );
}

/// A deck-side `/workspace` replica on its own sync channel.
struct Subscription {
    replica: Replica,
    link: oneshot::Receiver<ReplicaLink>,
    open: Option<ReplicaLink>,
}

impl Subscription {
    fn open(world: &mut World<MemoryStore>) -> Self {
        let replica = Replica::new(ReplicaConfig {
            stream: WORKSPACE_STREAM.to_owned(),
            schema_version: 1,
            registry: workspace_registry_v1(),
        })
        .expect("replica");
        let (link_tx, link) = oneshot::channel();
        let rpc = world.deck_rpc();
        world.deck_tasks.push(Box::pin(async move {
            let (driver, link) = open_replica_channel(&rpc).await.expect("open");
            drop(link_tx.send(link));
            drop(driver.serve().await);
        }));
        Self {
            replica,
            link,
            open: None,
        }
    }

    fn pump(&mut self) {
        if self.open.is_none() {
            self.open = self.link.try_recv().ok();
        }
        if let Some(link) = self.open.as_mut() {
            link.pump(&mut self.replica);
        }
    }
}

// WSPC-1, WSPC-12: the worker serves `/workspace` on the deck's sync
// channel, and a confirmed replica follows every applied action.
#[test]
fn a_deck_replica_follows_the_workspace_stream() {
    let mut world = provisioned();
    let mut subscription = Subscription::open(&mut world);
    for _ in 0..common::MAX_STEPS {
        world.step();
        subscription.pump();
        if subscription.replica.phase() == Phase::Live {
            break;
        }
    }
    assert_eq!(subscription.replica.phase(), Phase::Live, "case=live");

    let tab = tab(&mut world, PROJECT);
    attach_ok(&mut world, &tab, &demo_iid());
    let worker_state = world
        .worker
        .runtime
        .host()
        .owner()
        .state(WORKSPACE_STREAM)
        .cloned()
        .expect("/workspace registered");
    for _ in 0..common::MAX_STEPS {
        world.step();
        subscription.pump();
        if subscription.replica.state() == Some(&worker_state) {
            return;
        }
    }
    panic!("case=replica-converges");
}
