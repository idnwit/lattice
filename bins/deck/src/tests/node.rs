//! The deck over a real loopback `lattice-node` pair: the demo worker
//! serves its node's inbound connections, and the deck dials through its
//! own node as the binary does (R6.3).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Entity, Modifiers, VisualTestContext};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{AddWorkerFrame, LinkPath, LinkState, ShellFrame};
use lattice_link_contract::{Chain, NodeId, PeerAddr};
use lattice_node::{
    DataDirLock, LivePinError, NodeOptions, NodeRuntime, OpenInvite, PeerStatus, StatusMap,
};
use lattice_pairing::{Config, PeerPin, Role, load_config, load_or_create_identity, save_config};
use lattice_reliable_quic::QuicConn;
use tokio::sync::watch;

use super::{
    INCREMENT, counts, dialog_error, first_placement, open, open_dialog, shown, shown_count,
    submit_payload, worker_of, worker_payload,
};
use crate::demo_worker::{NodeWorker, serve_node};
use crate::host::DeckHost;
use crate::io::NodeIo;
use crate::link::{Connection, present};
use crate::startup::{self, PinnedWorker};

/// Hang backstop of one wait, not a latency bound; a reconnect waits one
/// `REDIAL_INTERVAL` plus a handshake. Set to 90 s after a 30 s deadline
/// timed out under CI workspace load while the link was already connected
/// (shown count still `None`); kept generous because this only detects hangs.
const DEADLINE: Duration = Duration::from_secs(90);

/// The relay host the deck shows on a relay path; the pair stays direct.
const RELAY_HOST: &str = "127.0.0.1";

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn free_ports<const N: usize>() -> [u16; N] {
    let sockets: Vec<UdpSocket> = (0..N)
        .map(|_| UdpSocket::bind(loopback(0)).expect("reserve udp port"))
        .collect();
    let ports: Vec<u16> = sockets
        .iter()
        .map(|socket| socket.local_addr().expect("reserved addr").port())
        .collect();
    ports.try_into().expect("exact port count")
}

/// Writes a valid zero-pin deck config to `dir`.
fn write_zero_pin_deck_config(dir: &Path) {
    let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
    save_config(dir, &config).expect("write config");
}

/// Writes a `config.toml` of `role` pinning `peer` at its loopback port.
fn write_config(dir: &Path, role: Role, own_port: u16, peer: NodeId, peer_port: u16) {
    let chains = match role {
        Role::Worker => vec![Chain::direct(loopback(own_port))],
        Role::Deck => Vec::new(),
    };
    let mut config = Config::new(role, chains, None).expect("valid config");
    let chain = Chain::direct(loopback(peer_port));
    let pin = PeerPin::new(peer, None, vec![PeerAddr::new(peer, chain)]).expect("pin");
    config.upsert_peer(pin).expect("pin usable");
    save_config(dir, &config).expect("write config");
}

/// A paired deck node and demo worker on loopback.
struct Pair {
    _dirs: [tempfile::TempDir; 2],
    io: Option<NodeIo>,
    workers: Vec<PinnedWorker>,
    selected: Option<NodeId>,
    status: watch::Receiver<StatusMap>,
    worker: NodeWorker,
    worker_id: NodeId,
}

impl Pair {
    fn peer_status(&self, peer: NodeId) -> Option<PeerStatus> {
        self.status.borrow().get(&peer).copied()
    }

    fn status_watch(&self) -> watch::Receiver<StatusMap> {
        self.status.clone()
    }
}

fn pair() -> Pair {
    let dirs = [
        tempfile::tempdir().expect("deck dir"),
        tempfile::tempdir().expect("worker dir"),
    ];
    let identity = |dir: &tempfile::TempDir| {
        load_or_create_identity(dir.path())
            .expect("identity")
            .node_id()
    };
    let (deck_id, worker_id) = (identity(&dirs[0]), identity(&dirs[1]));
    let [deck_port, worker_port, relay] = free_ports();
    write_config(
        dirs[0].path(),
        Role::Deck,
        deck_port,
        worker_id,
        worker_port,
    );
    write_config(
        dirs[1].path(),
        Role::Worker,
        worker_port,
        deck_id,
        deck_port,
    );
    let worker = serve_node(
        NodeRuntime::start(&NodeOptions::new(
            dirs[1].path().to_path_buf(),
            loopback(worker_port),
            loopback(relay),
        ))
        .expect("start worker node"),
        deck_id,
    )
    .expect("worker");
    let started = startup::start(dirs[0].path().to_path_buf(), loopback(deck_port), None)
        .expect("start deck node");
    let status = started.io.status_watch();
    Pair {
        _dirs: dirs,
        io: Some(started.io),
        workers: started.workers,
        selected: started.selected,
        status,
        worker,
        worker_id,
    }
}

/// An open deck window bound through `pair.io` to the demo worker.
fn deck(pair: &mut Pair) -> (Entity<DeckHost<QuicConn>>, VisualTestContext) {
    let io = pair.io.take().expect("deck io");
    let host =
        DeckHost::new(Box::new(io), pair.workers.clone(), pair.selected).expect("deck host builds");
    open(host)
}

/// Waits until `done` holds for the shown frame, at most `DEADLINE`.
fn wait(
    case: &str,
    host: &Entity<DeckHost<QuicConn>>,
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&ShellFrame) -> bool,
) -> ShellFrame {
    let started = Instant::now();
    loop {
        let frame = shown(host, cx);
        if done(&frame) {
            return frame;
        }
        assert!(
            started.elapsed() < DEADLINE,
            "case={case} timed out: count={:?} link={:?}",
            shown_count(&frame),
            frame.title_bar().link()
        );
        thread::sleep(Duration::from_millis(2));
    }
}

/// RC-20: the open link is exactly the deck node's current status.
fn link_follows_status(pair: &Pair, frame: &ShellFrame) -> bool {
    let status = pair.peer_status(pair.worker_id);
    let want = present(Connection::Open, status, RELAY_HOST);
    matches!(want, LinkState::Connected { .. }) && frame.title_bar().link() == Some(&want)
}

// R6.3: a deck session over a real node pair renders the demo, and an
// increment round-trips; the link shows the node's measured status.
#[test]
fn the_deck_over_a_node_pair_renders_the_demo_and_round_trips_an_increment() {
    let mut pair = pair();
    let (host, mut cx) = deck(&mut pair);
    wait("count-0", &host, &mut cx, counts("Count: 0"));
    let frame = wait("link", &host, &mut cx, |frame| {
        link_follows_status(&pair, frame)
    });
    assert!(
        matches!(
            frame.title_bar().link(),
            Some(LinkState::Connected {
                path: LinkPath::Direct,
                ..
            })
        ),
        "case=direct"
    );

    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    wait("count-1", &host, &mut cx, counts("Count: 1"));
}

// RC-21, RC-11, RC-19: a killed connection shows the worker offline with
// shown state kept; the RL-15 re-dial rebuilds the session, which renders
// and round-trips again.
#[test]
fn a_killed_connection_shows_offline_and_the_redial_rebuilds_the_session() {
    let mut pair = pair();
    let (host, mut cx) = deck(&mut pair);
    wait("count-0", &host, &mut cx, counts("Count: 0"));
    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    wait("count-1", &host, &mut cx, counts("Count: 1"));

    pair.worker.kill_connection();
    let offline = wait("offline", &host, &mut cx, |frame| {
        first_placement(frame)
            .is_some_and(|placement| matches!(placement.link(), LinkState::Offline { .. }))
    });
    assert_eq!(
        shown_count(&offline).as_deref(),
        Some("Count: 1"),
        "case=kept-while-offline"
    );

    wait("rebound", &host, &mut cx, |frame| {
        link_follows_status(&pair, frame)
    });
    assert!(host.read_with(&cx, |host, _| host.is_bound()), "case=bound");
    wait("count-kept", &host, &mut cx, counts("Count: 1"));
    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    wait("count-2", &host, &mut cx, counts("Count: 2"));
}

struct AddPair {
    _dirs: [tempfile::TempDir; 2],
    host: Entity<DeckHost<QuicConn>>,
    cx: VisualTestContext,
    worker_peer: NodeId,
    invite: OpenInvite,
    _worker: NodeWorker,
}

/// A zero-pin deck node and a demo worker node that pins nobody and has an
/// open invite.
fn add_pair() -> AddPair {
    let dirs = [
        tempfile::tempdir().expect("deck dir"),
        tempfile::tempdir().expect("worker dir"),
    ];
    let identity = |dir: &tempfile::TempDir| {
        load_or_create_identity(dir.path())
            .expect("identity")
            .node_id()
    };
    let (deck_id, worker_id) = (identity(&dirs[0]), identity(&dirs[1]));
    let [deck_port, worker_port, relay] = free_ports();
    write_zero_pin_deck_config(dirs[0].path());
    let chains = vec![Chain::direct(loopback(worker_port))];
    let config = Config::new(Role::Worker, chains, None).expect("worker config");
    save_config(dirs[1].path(), &config).expect("write config");
    let mut node = NodeRuntime::start(&NodeOptions::new(
        dirs[1].path().to_path_buf(),
        loopback(worker_port),
        loopback(relay),
    ))
    .expect("start worker node");
    let lock = DataDirLock::acquire(dirs[1].path()).expect("worker lock");
    let pairing = node.start_pairing(dirs[1].path(), lock).expect("pairing");
    let invite = pairing.open_invite().expect("invite");
    let worker = serve_node(node, deck_id).expect("worker");
    let started = startup::start(dirs[0].path().to_path_buf(), loopback(deck_port), None)
        .expect("start deck node");
    let host = DeckHost::new(Box::new(started.io), started.workers, started.selected)
        .expect("deck host builds");
    let (host, cx) = open(host);
    AddPair {
        _dirs: dirs,
        host,
        cx,
        worker_peer: worker_id,
        invite,
        _worker: worker,
    }
}

#[test]
fn adding_a_worker_live_over_real_nodes_persists_applies_and_renders() {
    let AddPair {
        _dirs,
        host,
        mut cx,
        worker_peer,
        invite,
        _worker,
    } = add_pair();
    let frame = shown(&host, &mut cx);
    assert!(frame.workers().is_empty(), "case=zero-pin-start");
    open_dialog(&host, &mut cx);
    // The rail before success is a mock-node test: here the deck dials at once.
    let (delivery, _) = submit_payload(&host, &mut cx, invite.payload());
    assert_eq!(delivery, Delivery::Accepted, "case=accepted");
    let frame = wait("paired", &host, &mut cx, |frame| {
        frame.add_worker() == &AddWorkerFrame::Closed
    });
    let short: String = worker_peer.to_hex().chars().take(12).collect();
    assert_eq!(frame.workers().len(), 1, "case=rail");
    assert_eq!(frame.workers()[0].id(), &worker_of(worker_peer), "case=id");
    assert_eq!(frame.workers()[0].title(), short, "case=title");
    wait("count-0", &host, &mut cx, counts("Count: 0"));
    // That first connection wrote the pin.
    let started = std::time::Instant::now();
    let saved = loop {
        let saved = load_config(_dirs[0].path()).expect("saved config");
        if !saved.peers().is_empty() {
            break saved;
        }
        assert!(
            started.elapsed() < super::WAIT_TIMEOUT,
            "case=paired timed out"
        );
        std::thread::sleep(super::ROUND_SLEEP);
    };
    assert_eq!(saved.peers().len(), 1, "case=one-pin");
    assert_eq!(saved.peers()[0].peer_id(), worker_peer, "case=pin-peer");
    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    wait("count-1", &host, &mut cx, counts("Count: 1"));
}

#[test]
fn a_real_node_live_pin_failure_restores_the_deck_config() {
    let dir = tempfile::tempdir().expect("deck dir");
    write_zero_pin_deck_config(dir.path());
    let [port] = free_ports();
    let mut node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(port),
    ))
    .expect("start deck node");
    let lock = DataDirLock::acquire(dir.path()).expect("lock");
    let pairing = node.start_pairing(dir.path(), lock).expect("pairing");
    node.shutdown().expect("shutdown deck node");
    let before = std::fs::read(dir.path().join(lattice_pairing::CONFIG_FILE)).expect("config");
    let io = NodeIo::new(node, pairing);
    let host = DeckHost::new(Box::new(io), Vec::new(), None).expect("deck host builds");
    let (host, mut cx) = open(host);
    open_dialog(&host, &mut cx);
    let (_worker_peer, payload, _) = worker_payload(51, "dead-node", 9060);
    let (delivery, frame) = submit_payload(&host, &mut cx, &payload);
    assert_eq!(delivery, Delivery::Accepted, "case=accepted");
    assert_eq!(
        dialog_error(&frame),
        Some(LivePinError::Closed.code()),
        "case=node-closed"
    );
    let after = std::fs::read(dir.path().join(lattice_pairing::CONFIG_FILE)).expect("config");
    assert_eq!(after, before, "case=config-restored");
    assert!(
        load_config(dir.path()).expect("config").peers().is_empty(),
        "case=no-pin"
    );
    assert!(frame.workers().is_empty(), "case=no-rail-entry");
}

#[test]
fn quitting_the_app_shuts_the_deck_node_down() {
    let mut pair = pair();
    let status = pair.status_watch();
    let io = pair.io.take().expect("deck io");
    let host =
        DeckHost::new(Box::new(io), pair.workers.clone(), pair.selected).expect("deck host builds");
    let app = gpui::TestAppContext::single();
    let host = app.update(|cx| crate::host::start(host, cx));
    assert!(status.has_changed().is_ok(), "case=running");
    app.quit();
    assert!(status.has_changed().is_err(), "case=shut_down");
    drop(host);
    drop(pair.worker);
}
