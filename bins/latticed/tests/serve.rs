//! A deck-role node against a real `latticed` over loopback UDP: pairing
//! by the config writers, provisioning, a project-bound session and pane
//! instance, sync replicas, restart with pane recovery, and the
//! unpinned-peer refusal (LD-7 to LD-14, IDR-4, PJ-41, SP-64).
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test failures are explicit harness failures"
)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{
    DEADLINE, Daemon, FakeProc, STORED, deck_config, fake_proc, free_port, identity, loopback,
    seed_projects, worker_config,
};
use lattice_app_package::{InventoryRequest, METHOD_INVENTORY, Package};
use lattice_deck_session::DeckPackages;
use lattice_link_contract::NodeId;
#[cfg(target_os = "linux")]
use lattice_metrics::{History, MX_MAX_MOUNTS};
use lattice_node::{NodeConn, NodeHandle, NodeIncoming, NodeOptions, NodeRuntime};
use lattice_reliable_quic::QuicConn;
use lattice_rpc::{MethodRouter, RpcConn};
use lattice_sync_channel::open_replica_channel;
use lattice_sync_replica::{Phase, Replica, ReplicaConfig, ReplicaInput};
use lattice_sync_state::{Node, Registry};
use lattice_workspace::{
    INSTANCES_STREAM, InstanceCreateRequest, InstanceCreateResponse, InstanceError, InstanceId,
    METHOD_INSTANCE_CREATE, METHOD_SESSION_CREATE, PROJECTS_STREAM, SessionCreateRequest,
    SessionCreateResponse, decode_canonical, encode_canonical, instance_state_stream_name,
    instances_registry_v1, projects_registry_v1,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::task::LocalSet;

/// One worker data dir, its deck, and the sample and demo packages.
struct Setup {
    worker_dir: tempfile::TempDir,
    deck_dir: tempfile::TempDir,
    worker: NodeId,
    port: u16,
    _proc: FakeProc,
}

fn setup() -> Setup {
    let worker_dir = tempfile::tempdir().expect("worker dir");
    let deck_dir = tempfile::tempdir().expect("deck dir");
    let port = free_port();
    let worker = identity(worker_dir.path());
    let deck = identity(deck_dir.path());
    worker_config(worker_dir.path(), port, &[deck]);
    deck_config(deck_dir.path(), worker, port);
    seed_projects(worker_dir.path(), worker_dir.path());
    let proc = fake_proc(worker_dir.path());
    Setup {
        worker_dir,
        deck_dir,
        worker,
        port,
        _proc: proc,
    }
}

/// A node on `dir`'s config with no relay (PAIR-39) at an ephemeral port.
fn node(dir: &Path) -> NodeHandle {
    NodeRuntime::start(&NodeOptions::configured(dir.to_path_buf(), loopback(0))).expect("node")
}

/// Connects, retrying while a restarted worker comes up.
fn connect(node: &NodeHandle, worker: NodeId) -> NodeConn {
    let started = Instant::now();
    loop {
        match node.connect_with_timeout(worker, Duration::from_secs(3)) {
            Ok(conn) => return conn,
            Err(error) => assert!(started.elapsed() < DEADLINE, "case=connect {error}"),
        }
    }
}

fn packages() -> Vec<Package> {
    [
        lattice_demo_package::PACKAGE_BYTES,
        lattice_sample_package::PACKAGE_BYTES,
    ]
    .iter()
    .map(|bytes| Package::decode(bytes).expect("committed package"))
    .collect()
}

fn executor() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("executor")
}

/// Serves the worker's `pkg.get` calls from the embedded packages (PP-45).
fn serve_deck_packages(conn: &mut NodeConn, embedded: &DeckPackages) {
    let mut streams = conn.incoming().expect("deck streams");
    let mut router = MethodRouter::new();
    embedded.register(&mut router);
    tokio::task::spawn_local(async move {
        while let Some(NodeIncoming::Call(call)) = streams.next().await {
            drop(router.dispatch(call).await);
        }
    });
}

/// One unary call; `None` when the worker reset it.
async fn call<Q: Serialize, A: DeserializeOwned + Serialize>(
    rpc: &RpcConn<QuicConn>,
    method: &str,
    request: &Q,
) -> Option<A> {
    let bytes = rpc
        .unary_call_bytes(method, &encode_canonical(request))
        .await
        .ok()?;
    Some(decode_canonical(&bytes).expect("canonical answer"))
}

fn replica(stream: &str, registry: fn() -> Registry) -> Replica {
    Replica::new(ReplicaConfig {
        stream: stream.to_owned(),
        schema_version: 1,
        registry: registry(),
    })
    .expect("replica")
}

/// Opens one sync channel for `replica` and pumps it until live with a
/// state `done` accepts; then closes the channel.
async fn follow(rpc: &RpcConn<QuicConn>, replica: &mut Replica, done: impl Fn(&Node) -> bool) {
    let (driver, mut link) = open_replica_channel(rpc).await.expect("open sync channel");
    let task = tokio::task::spawn_local(async move { drop(driver.serve().await) });
    let started = Instant::now();
    while !(replica.phase() == Phase::Live && replica.state().is_some_and(&done)) {
        assert!(
            started.elapsed() < DEADLINE,
            "case=replica {}",
            replica.stream()
        );
        link.pump(replica);
        tokio::select! {
            () = link.ready() => {}
            () = tokio::time::sleep(Duration::from_millis(10)) => {}
        }
    }
    if !link.is_closed() {
        replica.handle(ReplicaInput::ChannelClosed);
    }
    task.abort();
}

fn has_key(key: &str) -> impl Fn(&Node) -> bool + '_ {
    move |node| matches!(node, Node::Map(entries) if entries.contains_key(key))
}

/// Whether `/instances` holds `iid` as a pane-mode instance in phase
/// `running` (IDR-4, LD-27).
fn running_pane(iid: &str) -> impl Fn(&Node) -> bool + '_ {
    move |node| {
        let Node::Map(entries) = node else {
            return false;
        };
        let Some(Node::Object(record)) = entries.get(iid) else {
            return false;
        };
        record.fields.get("mode") == Some(&Node::string("pane"))
            && record.fields.get("phase") == Some(&Node::string("running"))
    }
}

/// `instance.create` of the sample in [`STORED`], retried while the worker
/// still provisions it (IR: `unknown_app`).
async fn create_sample(rpc: &RpcConn<QuicConn>) -> String {
    let request = InstanceCreateRequest {
        app: lattice_sample_package::APP_ID.to_owned(),
        project: STORED.to_owned(),
    };
    let started = Instant::now();
    loop {
        match call(rpc, METHOD_INSTANCE_CREATE, &request).await {
            Some(InstanceCreateResponse::Ok(iid)) => return iid,
            Some(InstanceCreateResponse::Error(InstanceError::UnknownApp)) => {}
            other => panic!("case=instance.create {other:?}"),
        }
        assert!(started.elapsed() < DEADLINE, "case=provisioned");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The deck's replicas across worker lifetimes.
struct Replicas {
    projects: Replica,
    instances: Replica,
}

/// First lifetime: offer, session, instance, replicas; returns the iid.
async fn first_lifetime(
    rpc: &RpcConn<QuicConn>,
    embedded: &DeckPackages,
    replicas: &mut Replicas,
) -> String {
    let offer = InventoryRequest::of(&embedded.ids());
    let bytes = rpc
        .unary_call_bytes(
            METHOD_INVENTORY,
            &lattice_app_package::encode_canonical(&offer),
        )
        .await
        .expect("pkg.inventory answers");
    assert!(!bytes.is_empty(), "case=inventory answer");
    follow(rpc, &mut replicas.projects, has_key(STORED)).await;
    let session = SessionCreateRequest {
        project: STORED.to_owned(),
        title: "Build".to_owned(),
    };
    let created: Option<SessionCreateResponse> = call(rpc, METHOD_SESSION_CREATE, &session).await;
    assert!(
        matches!(created, Some(SessionCreateResponse::Ok(_))),
        "case=session {created:?}"
    );
    let iid = create_sample(rpc).await;
    follow(rpc, &mut replicas.instances, has_key(&iid)).await;
    for method in ["nope.method", "test.echo"] {
        let reset = rpc.unary_call_bytes(method, &[]).await;
        assert!(reset.is_err(), "case=LD-10 LD-11 {method} resets");
    }
    iid
}

#[test]
fn a_paired_deck_works_in_a_project_and_sees_a_reset_after_restart() {
    let setup = setup();
    let embedded = DeckPackages::new(&packages());
    let mut deck = node(setup.deck_dir.path());
    let mut replicas = Replicas {
        projects: replica(PROJECTS_STREAM, projects_registry_v1),
        instances: replica(INSTANCES_STREAM, instances_registry_v1),
    };
    let executor = executor();

    let daemon = Daemon::start(setup.worker_dir.path(), setup.port);
    let mut conn = connect(&deck, setup.worker);
    let iid = LocalSet::new().block_on(&executor, async {
        serve_deck_packages(&mut conn, &embedded);
        first_lifetime(&conn.rpc(), &embedded, &mut replicas).await
    });
    let before = (
        replicas.projects.incarnation(),
        replicas.instances.incarnation(),
    );
    let (status, _, stderr) = daemon.stop("TERM");
    assert!(status.success(), "case=clean stop {stderr}");

    // The same deck node stays up across the worker restart: once the
    // stale session passes SESSION_STALE the deck's outbound traffic
    // re-initiates the link (CX-69) instead of waiting for LOST_TIMEOUT.
    // Measured decomposition on loopback: the link session is replaced
    // about 8 s after the restart (staleness boundary plus outbound
    // trigger latency), and the reliable layer's redial handshake then
    // completes the connect; without CX-69 the same flow takes 17-22 s
    // because initiation admission waits for LOST_TIMEOUT. The replicas
    // persist, so they resume against the new worker lifetime either way.
    let restart_started = Instant::now();
    let daemon = Daemon::start(setup.worker_dir.path(), setup.port);
    let conn = connect(&deck, setup.worker);
    let reconnected = restart_started.elapsed();
    assert!(
        reconnected < Duration::from_secs(15),
        "case=reconnect_bound {reconnected:?}"
    );
    LocalSet::new().block_on(&executor, async {
        let rpc = conn.rpc();
        follow(&rpc, &mut replicas.projects, has_key(STORED)).await;
        follow(&rpc, &mut replicas.instances, running_pane(&iid)).await;
    });
    assert_ne!(
        replicas.projects.incarnation(),
        before.0,
        "case=PJ-41 fresh /projects"
    );
    assert_ne!(
        replicas.instances.incarnation(),
        before.1,
        "case=LD-14 fresh /instances"
    );
    let (status, _, stderr) = daemon.stop("TERM");
    assert!(status.success(), "case=clean stop {stderr}");
    deck.shutdown().expect("deck shutdown");
}

#[cfg(target_os = "linux")]
/// The stats singleton of `/instances` once it runs.
fn running_stats(node: &Node) -> Option<String> {
    let Node::Map(entries) = node else {
        return None;
    };
    entries.iter().find_map(|(iid, record)| match record {
        Node::Object(record)
            if record.fields.get("app") == Some(&Node::string(lattice_stats_package::APP_ID))
                && record.fields.get("phase") == Some(&Node::string("running")) =>
        {
            Some(iid.clone())
        }
        _ => None,
    })
}

#[cfg(target_os = "linux")]
/// Decodes the committed metrics history of `node`.
fn metrics(node: &Node) -> Option<History> {
    History::from_node(node).ok()
}

// MX-49, FS-73: the installed package reads the mount table and disk usage
// under its own manifest grants, with no fake host in between.
#[cfg(target_os = "linux")]
#[test]
fn installed_stats_package_samples_the_real_host_under_its_own_grants() {
    let setup = setup();
    let stats = Package::decode(lattice_stats_package::PACKAGE_BYTES).expect("committed package");
    let embedded = DeckPackages::new(&[stats]);
    let mut deck = node(setup.deck_dir.path());
    let daemon = Daemon::start(setup.worker_dir.path(), setup.port);
    let mut conn = connect(&deck, setup.worker);
    let history = LocalSet::new().block_on(&executor(), async {
        serve_deck_packages(&mut conn, &embedded);
        let rpc = conn.rpc();
        let offer = InventoryRequest::of(&embedded.ids());
        rpc.unary_call_bytes(
            METHOD_INVENTORY,
            &lattice_app_package::encode_canonical(&offer),
        )
        .await
        .expect("pkg.inventory answers");
        let mut instances = replica(INSTANCES_STREAM, instances_registry_v1);
        follow(&rpc, &mut instances, |node| running_stats(node).is_some()).await;
        let iid = instances
            .state()
            .and_then(running_stats)
            .expect("running stats instance");
        let mut state = replica(
            &instance_state_stream_name(&InstanceId::new(&iid).expect("iid")),
            lattice_stats_package::stats_registry,
        );
        follow(&rpc, &mut state, |node| metrics(node).is_some()).await;
        state.state().and_then(metrics).expect("metrics history")
    });
    let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").expect("mountinfo oracle");
    let groups = lattice_stats_common::parse_disk_groups(&mountinfo);
    let expected: Vec<String> = groups
        .iter()
        .take(MX_MAX_MOUNTS)
        .map(|group| group.mount_point.clone())
        .collect();
    assert_eq!(history.mounts(), expected, "case=mounts");
    let sample = history.samples().first().expect("first sample");
    assert_eq!(sample.disks().len(), expected.len(), "case=disk-rows");
    // Only on a host with more readable mounts than the timer grant's
    // concurrent sleeps does this also prove that a read frees its sleep.
    for (mount, disk) in expected.iter().zip(sample.disks()) {
        // A pool entry also needs its other datasets, which may be private.
        let single = groups
            .iter()
            .any(|group| &group.mount_point == mount && group.members.len() == 1);
        let readable = single && std::fs::File::open(mount).is_ok();
        assert!(disk.is_some() || !readable, "case=disk-usage mount={mount}");
    }
    let (status, _, stderr) = daemon.stop("TERM");
    assert!(status.success(), "case=clean stop {stderr}");
    deck.shutdown().expect("deck shutdown");
}

// LD-7, SM-10: a peer the worker never pinned is refused.
#[test]
fn an_unpinned_peer_is_refused() {
    let setup = setup();
    let stranger_dir = tempfile::tempdir().expect("stranger dir");
    identity(stranger_dir.path());
    deck_config(stranger_dir.path(), setup.worker, setup.port);
    let daemon = Daemon::start(setup.worker_dir.path(), setup.port);
    let mut stranger = node(stranger_dir.path());
    let refused = stranger.connect_with_timeout(setup.worker, Duration::from_secs(3));
    assert!(refused.is_err(), "case=refused");
    let mut deck = node(setup.deck_dir.path());
    let _conn = connect(&deck, setup.worker);
    let (status, _, stderr) = daemon.stop("TERM");
    assert!(status.success(), "case=LD-9 still serving {stderr}");
    stranger.shutdown().expect("stranger shutdown");
    deck.shutdown().expect("deck shutdown");
}
