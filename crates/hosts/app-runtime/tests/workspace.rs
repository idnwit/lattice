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
    METHOD_SESSION_CREATE, METHOD_SESSION_KILL, METHOD_SESSION_RENAME, METHOD_TAB_CLOSE,
    METHOD_TAB_CREATE, METHOD_TAB_RENAME, PlacementAttachRequest, PlacementAttachResponse,
    PlacementDetachRequest, PlacementDetachResponse, SessionCreateRequest, SessionCreateResponse,
    SessionKillRequest, SessionKillResponse, SessionRenameRequest, SessionRenameResponse,
    TabCloseRequest, TabCloseResponse, TabCreateRequest, TabCreateResponse, TabRenameRequest,
    TabRenameResponse, WORKSPACE_STREAM, WSPC_MAX_TITLE_BYTES, WorkspaceError, decode_canonical,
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

fn workspace_root(world: &World<MemoryStore>) -> lattice_sync_state::Node {
    world
        .worker
        .runtime
        .host()
        .owner()
        .state(WORKSPACE_STREAM)
        .cloned()
        .expect("/workspace registered")
}

fn assert_renamed_session_and_tab(
    root: &lattice_sync_state::Node,
    s: &str,
    s_title: &str,
    t: &str,
    t_title: &str,
) {
    let lattice_sync_state::Node::Object(ws) = root else {
        panic!("workspace object");
    };
    let Some(lattice_sync_state::Node::List(sessions)) = ws.fields.get("sessions") else {
        panic!("sessions list");
    };
    let lattice_sync_state::Node::Object(sess) = &sessions[0] else {
        panic!("session object");
    };
    assert_eq!(
        sess.fields.get("id"),
        Some(&lattice_sync_state::Node::string(s))
    );
    assert_eq!(
        sess.fields.get("title"),
        Some(&lattice_sync_state::Node::string(s_title))
    );
    let Some(lattice_sync_state::Node::List(tabs)) = sess.fields.get("tabs") else {
        panic!("tabs list");
    };
    let lattice_sync_state::Node::Object(tab_obj) = &tabs[0] else {
        panic!("tab object");
    };
    assert_eq!(
        tab_obj.fields.get("id"),
        Some(&lattice_sync_state::Node::string(t))
    );
    assert_eq!(
        tab_obj.fields.get("title"),
        Some(&lattice_sync_state::Node::string(t_title))
    );
}

fn rename_session(world: &mut World<MemoryStore>, id: &str, title: &str) -> SessionRenameResponse {
    call(
        world,
        METHOD_SESSION_RENAME,
        &SessionRenameRequest {
            session: id.to_owned(),
            title: title.to_owned(),
        },
    )
}

fn rename_tab(world: &mut World<MemoryStore>, id: &str, title: &str) -> TabRenameResponse {
    call(
        world,
        METHOD_TAB_RENAME,
        &TabRenameRequest {
            tab: id.to_owned(),
            title: title.to_owned(),
        },
    )
}

// WSPC-47, WSR-9: session.rename and tab.rename keep ids intact, enforce
// WSPC_MAX_TITLE_BYTES, and return unknown_session / unknown_tab for missing ids.
#[test]
fn session_and_tab_rename_validate_and_preserve_ids() {
    let mut world = provisioned();
    let SessionCreateResponse::Ok(s) = session(&mut world, PROJECT) else {
        panic!("session refused");
    };
    let TabCreateResponse::Ok(t) = call(
        &mut world,
        METHOD_TAB_CREATE,
        &TabCreateRequest {
            session: s.clone(),
            title: "Init".to_owned(),
        },
    ) else {
        panic!("tab refused");
    };

    let over = "t".repeat(WSPC_MAX_TITLE_BYTES + 1);
    assert_eq!(
        rename_session(&mut world, "absent", "X"),
        SessionRenameResponse::Error(WorkspaceError::UnknownSession)
    );
    assert_eq!(
        rename_session(&mut world, &s, &over),
        SessionRenameResponse::Error(WorkspaceError::BoundsExceeded)
    );
    assert_eq!(
        rename_session(&mut world, &s, "RenamedSession"),
        SessionRenameResponse::Ok
    );

    assert_eq!(
        rename_tab(&mut world, "absent", "X"),
        TabRenameResponse::Error(WorkspaceError::UnknownTab)
    );
    assert_eq!(
        rename_tab(&mut world, &t, &over),
        TabRenameResponse::Error(WorkspaceError::BoundsExceeded)
    );
    assert_eq!(
        rename_tab(&mut world, &t, "RenamedTab"),
        TabRenameResponse::Ok
    );

    assert_renamed_session_and_tab(
        &workspace_root(&world),
        &s,
        "RenamedSession",
        &t,
        "RenamedTab",
    );
}

// WSPC-48, WSPC-50, WSPC-46: tab.close keeps empty parent session and closes
// unattached pane-mode instances while leaving shared-tab and scoped instances alive.
#[test]
fn tab_close_keeps_empty_session_and_closes_only_unattached_panes() {
    let mut world = provisioned();
    let only_tab_pane = sample_in(&mut world, PROJECT);
    let shared_pane = sample_in(&mut world, PROJECT);
    let SessionCreateResponse::Ok(s1) = session(&mut world, PROJECT) else {
        panic!("s1 refused");
    };
    let TabCreateResponse::Ok(t1) = call(
        &mut world,
        METHOD_TAB_CREATE,
        &TabCreateRequest {
            session: s1.clone(),
            title: "T1".to_owned(),
        },
    ) else {
        panic!("t1 refused");
    };
    let t2 = tab(&mut world, PROJECT);
    attach_ok(&mut world, &t1, &only_tab_pane);
    attach_ok(&mut world, &t1, &shared_pane);
    attach_ok(&mut world, &t1, &demo_iid());
    attach_ok(&mut world, &t2, &shared_pane);

    let resp: TabCloseResponse = call(&mut world, METHOD_TAB_CLOSE, &TabCloseRequest { tab: t1 });
    assert_eq!(resp, TabCloseResponse::Ok);

    world.until("unattached-pane-closed", |world| {
        !world.worker.has_record(&only_tab_pane)
    });
    assert_eq!(
        world.worker.phase(&shared_pane),
        Some(InstancePhase::Running),
        "case=shared-pane-stays"
    );
    assert_eq!(
        world.worker.phase(&demo_iid()),
        Some(InstancePhase::Running),
        "case=scoped-instance-stays"
    );
    // Parent session s1 remains with 0 tabs (WSPC-46, WSPC-48).
    let lattice_sync_state::Node::Object(ws) = workspace_root(&world) else {
        panic!("workspace object");
    };
    let Some(lattice_sync_state::Node::List(sessions)) = ws.fields.get("sessions") else {
        panic!("sessions");
    };
    assert_eq!(sessions.len(), 2);
    let lattice_sync_state::Node::Object(sess1) = &sessions[0] else {
        panic!("sess1");
    };
    assert_eq!(
        sess1.fields.get("id"),
        Some(&lattice_sync_state::Node::string(&s1))
    );
    assert_eq!(
        sess1.fields.get("tabs"),
        Some(&lattice_sync_state::Node::List(Vec::new()))
    );
}

// WSPC-49, WSPC-50: session.kill removes session + tabs and closes unattached
// pane-mode instances while leaving scoped and still-attached instances alive.
#[test]
fn session_kill_removes_session_and_closes_only_unattached_panes() {
    let mut world = provisioned();
    let pane_a = sample_in(&mut world, PROJECT);
    let pane_shared = sample_in(&mut world, PROJECT);
    let SessionCreateResponse::Ok(s1) = session(&mut world, PROJECT) else {
        panic!("s1");
    };
    let TabCreateResponse::Ok(t1) = call(
        &mut world,
        METHOD_TAB_CREATE,
        &TabCreateRequest {
            session: s1.clone(),
            title: "T1".to_owned(),
        },
    ) else {
        panic!("t1");
    };
    let t_other = tab(&mut world, PROJECT);
    attach_ok(&mut world, &t1, &pane_a);
    attach_ok(&mut world, &t1, &pane_shared);
    attach_ok(&mut world, &t1, &demo_iid());
    attach_ok(&mut world, &t_other, &pane_shared);

    let resp: SessionKillResponse = call(
        &mut world,
        METHOD_SESSION_KILL,
        &SessionKillRequest { session: s1 },
    );
    assert_eq!(resp, SessionKillResponse::Ok);

    world.until("killed-session-pane-closed", |world| {
        !world.worker.has_record(&pane_a)
    });
    assert_eq!(
        world.worker.phase(&pane_shared),
        Some(InstancePhase::Running),
        "case=still-attached-stays"
    );
    assert_eq!(
        world.worker.phase(&demo_iid()),
        Some(InstancePhase::Running),
        "case=scoped-stays"
    );
    let lattice_sync_state::Node::Object(ws) = workspace_root(&world) else {
        panic!("workspace object");
    };
    let Some(lattice_sync_state::Node::List(sessions)) = ws.fields.get("sessions") else {
        panic!("sessions");
    };
    assert_eq!(sessions.len(), 1);
}
