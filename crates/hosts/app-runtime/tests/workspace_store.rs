//! The durable workspace store of `14-workspace-store.md` through the
//! runtime: write-before-delta ordering, restart recovery by snapshot
//! under a fresh incarnation, startup refusal of a corrupt or oversized
//! store, and id uniqueness across restarts.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::collections::BTreeSet;
use std::path::Path;

use common::{PROJECT, World, built_in};
use lattice_app_host::ProjectId;
use lattice_app_runtime::{
    StateSchema, WSPC_STORE_FILE, WSPC_STORE_MAX_BYTES, WorkerRuntime, WorkspaceStore,
};
use lattice_app_service::Entropy;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sample_package::APP_ID;
use lattice_sync_channel::{ReplicaLink, open_replica_channel};
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_sync_state::Node;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::{
    InstanceCreateResponse, InstanceId, METHOD_PLACEMENT_ATTACH, METHOD_SESSION_CREATE,
    METHOD_SESSION_KILL, METHOD_SESSION_RENAME, METHOD_TAB_CLOSE, METHOD_TAB_CREATE,
    METHOD_TAB_RENAME, PlacementAttachRequest, PlacementAttachResponse, SessionCreateRequest,
    SessionCreateResponse, SessionKillRequest, SessionKillResponse, SessionRenameRequest,
    SessionRenameResponse, TabCloseRequest, TabCloseResponse, TabCreateRequest, TabCreateResponse,
    TabRenameRequest, TabRenameResponse, WORKSPACE_STREAM, decode_canonical, encode_canonical,
    workspace_registry_v1,
};
use tokio::sync::oneshot;

fn os_entropy() -> Entropy {
    Box::new(|out| getrandom::fill(out).is_ok())
}

/// A runtime over the durable workspace store of `dir` with the demo
/// schema and the fixture project set.
fn durable_runtime(dir: &Path) -> WorkerRuntime<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let (store, tree) = WorkspaceStore::load(dir).expect("store loads");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let mut runtime = WorkerRuntime::with_workspace_store(cache, engine, os_entropy(), store, tree)
        .expect("runtime");
    runtime.register_schema(
        lattice_demo_package::APP_ID,
        StateSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: lattice_demo_package::demo_registry,
        },
    );
    runtime.set_projects(BTreeSet::from([ProjectId::new(PROJECT).expect("project")]));
    runtime
}

/// A live deck replica of `/workspace`: its incarnation and state.
fn replicate(world: &mut World<MemoryStore>) -> (u64, Node) {
    let mut replica = Replica::new(ReplicaConfig {
        stream: WORKSPACE_STREAM.to_owned(),
        schema_version: 1,
        registry: workspace_registry_v1(),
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
            let state = replica.state().cloned().expect("live state");
            return (replica.incarnation(), state);
        }
    }
    panic!("case=workspace replica never went live");
}

fn session(world: &mut World<MemoryStore>, title: &str) -> String {
    let request = SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: title.to_owned(),
    };
    let bytes = world
        .call(METHOD_SESSION_CREATE, encode_canonical(&request))
        .expect("session answers");
    match decode_canonical(&bytes).expect("canonical") {
        SessionCreateResponse::Ok(id) => id,
        other => panic!("case=session refused {other:?}"),
    }
}

fn tab(world: &mut World<MemoryStore>, session: &str) -> String {
    let request = TabCreateRequest {
        session: session.to_owned(),
        title: "Main".to_owned(),
    };
    let bytes = world
        .call(METHOD_TAB_CREATE, encode_canonical(&request))
        .expect("tab answers");
    match decode_canonical(&bytes).expect("canonical") {
        TabCreateResponse::Ok(id) => id,
        other => panic!("case=tab refused {other:?}"),
    }
}

fn attach(world: &mut World<MemoryStore>, tab: &str, iid: &InstanceId) -> String {
    let request = PlacementAttachRequest {
        tab: tab.to_owned(),
        instance: iid.as_str().to_owned(),
    };
    let bytes = world
        .call(METHOD_PLACEMENT_ATTACH, encode_canonical(&request))
        .expect("attach answers");
    match decode_canonical(&bytes).expect("canonical") {
        PlacementAttachResponse::Ok(id) => id,
        other => panic!("case=attach refused {other:?}"),
    }
}

fn sample_in(world: &mut World<MemoryStore>) -> InstanceId {
    match world.create_in(APP_ID, PROJECT) {
        InstanceCreateResponse::Ok(iid) => InstanceId::new(&iid).expect("iid"),
        other => panic!("case=create refused {other:?}"),
    }
}

fn session_ids(state: &Node) -> Vec<String> {
    let Node::Object(root) = state else {
        panic!("case=root object");
    };
    let Some(Node::List(sessions)) = root.fields.get("sessions") else {
        panic!("case=sessions list");
    };
    sessions
        .iter()
        .filter_map(|session| {
            let Node::Object(object) = session else {
                return None;
            };
            match object.fields.get("id") {
                Some(Node::String(id)) => Some(id.clone()),
                _ => None,
            }
        })
        .collect()
}

fn placement_count(state: &Node) -> usize {
    let mut count = 0;
    count_placements(state, &mut count);
    count
}

fn count_placements(node: &Node, count: &mut usize) {
    match node {
        Node::Object(object) if object.type_name == "placement" => *count += 1,
        Node::Object(object) => object
            .fields
            .values()
            .for_each(|node| count_placements(node, count)),
        Node::List(items) => items.iter().for_each(|node| count_placements(node, count)),
        Node::Map(entries) => entries
            .values()
            .for_each(|node| count_placements(node, count)),
        _ => {}
    }
}

// WST-5, LD-26: sessions, tabs, and placements survive a restart; the
// restarted worker serves the same tree by snapshot under a fresh
// incarnation.
#[test]
fn the_workspace_tree_survives_a_restart() {
    let dir = tempfile::tempdir().expect("data dir");
    let (first_incarnation, first_state) = {
        let mut world = World::connect(durable_runtime(dir.path()), &built_in());
        world.until_provisioned(2);
        let session = session(&mut world, "Build");
        let tab = tab(&mut world, &session);
        let iid = sample_in(&mut world);
        attach(&mut world, &tab, &iid);
        let replicated = replicate(&mut world);
        drop(world.shutdown());
        replicated
    };
    assert_eq!(placement_count(&first_state), 1, "case=placement attached");
    let mut world = World::connect(durable_runtime(dir.path()), &built_in());
    let (second_incarnation, second_state) = replicate(&mut world);
    assert_ne!(
        first_incarnation, second_incarnation,
        "case=fresh incarnation"
    );
    assert_eq!(first_state, second_state, "case=same tree by snapshot");
}

// WST-3, WST-9: the store write lands inside the action's serialized
// step, before the delta publishes, so the file already holds the tree
// when the answer arrives.
#[test]
fn the_store_write_precedes_the_answer() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(durable_runtime(dir.path()), &built_in());
    let session = session(&mut world, "Build");
    let bytes = std::fs::read(dir.path().join(WSPC_STORE_FILE)).expect("store written");
    let tree =
        lattice_sync_state::decode_node(&bytes, &workspace_registry_v1()).expect("store decodes");
    assert!(
        session_ids(&tree).contains(&session),
        "case=store holds the session at answer time"
    );
}

// WST-7: an absent store file is an empty workspace, and later actions
// still write the store.
#[test]
fn an_absent_store_is_an_empty_workspace() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(durable_runtime(dir.path()), &built_in());
    let (_, state) = replicate(&mut world);
    assert!(session_ids(&state).is_empty(), "case=empty");
    assert!(
        !dir.path().join(WSPC_STORE_FILE).exists(),
        "case=no file before the first action"
    );
}

// WST-6, WST-8: a corrupt or oversized store stops the load; it is never
// silently discarded.
#[test]
fn a_corrupt_or_oversized_store_fails_to_load() {
    let cases = [
        ("garbage", vec![0xff, 0x00, 0x13, 0x37]),
        ("empty_file", Vec::new()),
        ("oversized", vec![0x03; WSPC_STORE_MAX_BYTES + 1]),
    ];
    for (name, bytes) in cases {
        let dir = tempfile::tempdir().expect("data dir");
        std::fs::write(dir.path().join(WSPC_STORE_FILE), bytes).expect("write");
        assert!(WorkspaceStore::load(dir.path()).is_err(), "case={name}");
    }
}

// WST-10: ids allocated after a restart never reuse the loaded ones, so
// the uniqueness of WSPC-22 extends across restarts.
#[test]
fn ids_allocated_after_a_restart_never_collide() {
    let dir = tempfile::tempdir().expect("data dir");
    let first = {
        let mut world = World::connect(durable_runtime(dir.path()), &built_in());
        let id = session(&mut world, "one");
        drop(world.shutdown());
        id
    };
    let mut world = World::connect(durable_runtime(dir.path()), &built_in());
    let second = session(&mut world, "two");
    assert_ne!(first, second, "case=no collision");
    let (_, state) = replicate(&mut world);
    let ids = session_ids(&state);
    assert!(
        ids.contains(&first) && ids.contains(&second),
        "case=both sessions {ids:?}"
    );
}

// WST-4: a failed store write resets the action and leaves both the
// store and `/workspace` unchanged.
#[cfg(unix)]
#[test]
fn a_failed_store_write_resets_and_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(durable_runtime(dir.path()), &built_in());
    let original = std::fs::metadata(dir.path()).expect("meta").permissions();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500))
        .expect("read-only");
    let request = SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: "lost".to_owned(),
    };
    let answer = world.call(METHOD_SESSION_CREATE, encode_canonical(&request));
    std::fs::set_permissions(dir.path(), original).expect("restore");
    assert_eq!(answer, None, "case=call reset");
    assert!(
        !dir.path().join(WSPC_STORE_FILE).exists(),
        "case=no store file"
    );
    let (_, state) = replicate(&mut world);
    assert!(session_ids(&state).is_empty(), "case=workspace unchanged");
}

fn call_unit<
    Q: serde::Serialize,
    A: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
>(
    world: &mut World<MemoryStore>,
    method: &str,
    request: &Q,
    want: A,
) {
    let bytes = world
        .call(method, encode_canonical(request))
        .expect("answers");
    assert_eq!(decode_canonical::<A>(&bytes), Ok(want));
}

fn first_session_and_tab(state: &Node) -> (&str, &str, &str, usize) {
    let Node::Object(ws) = state else {
        panic!("workspace object");
    };
    let Some(Node::List(sessions)) = ws.fields.get("sessions") else {
        panic!("sessions");
    };
    let Node::Object(sess) = &sessions[0] else {
        panic!("session");
    };
    let Some(Node::String(sess_title)) = sess.fields.get("title") else {
        panic!("session title");
    };
    let Some(Node::List(tabs)) = sess.fields.get("tabs") else {
        panic!("tabs");
    };
    let Node::Object(tab_obj) = &tabs[0] else {
        panic!("tab");
    };
    let Some(Node::String(tab_id)) = tab_obj.fields.get("id") else {
        panic!("tab id");
    };
    let Some(Node::String(tab_title)) = tab_obj.fields.get("title") else {
        panic!("tab title");
    };
    (sess_title, tab_id, tab_title, tabs.len())
}

// WST-3, WST-5: session.rename, tab.rename, tab.close, and session.kill
// persist through the durable store across restarts.
#[test]
fn rename_close_and_kill_persist_across_restarts() {
    let dir = tempfile::tempdir().expect("data dir");
    let (s1, s2, t1) = {
        let mut world = World::connect(durable_runtime(dir.path()), &built_in());
        let s1 = session(&mut world, "One");
        let s2 = session(&mut world, "Two");
        let t1 = tab(&mut world, &s1);
        let t2 = tab(&mut world, &s1);
        call_unit(
            &mut world,
            METHOD_SESSION_RENAME,
            &SessionRenameRequest {
                session: s1.clone(),
                title: "OneRenamed".to_owned(),
            },
            SessionRenameResponse::Ok,
        );
        call_unit(
            &mut world,
            METHOD_TAB_RENAME,
            &TabRenameRequest {
                tab: t1.clone(),
                title: "TabRenamed".to_owned(),
            },
            TabRenameResponse::Ok,
        );
        call_unit(
            &mut world,
            METHOD_TAB_CLOSE,
            &TabCloseRequest { tab: t2 },
            TabCloseResponse::Ok,
        );
        call_unit(
            &mut world,
            METHOD_SESSION_KILL,
            &SessionKillRequest {
                session: s2.clone(),
            },
            SessionKillResponse::Ok,
        );
        drop(world.shutdown());
        (s1, s2, t1)
    };

    let mut world = World::connect(durable_runtime(dir.path()), &built_in());
    let (_, state) = replicate(&mut world);
    assert_eq!(session_ids(&state), vec![s1]);
    assert!(!session_ids(&state).contains(&s2));
    assert_eq!(
        first_session_and_tab(&state),
        ("OneRenamed", t1.as_str(), "TabRenamed", 1)
    );
}
