//! The deck over a real loopback `lattice-node` pair: the demo worker
//! serves its node's inbound connections, and the deck dials through its
//! own node as the binary does (R6.3).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Entity, Modifiers, VisualTestContext};
use lattice_deck_model::{LinkPath, LinkState, ShellFrame, WorkerId};
use lattice_link_contract::{Chain, NodeId, PeerAddr};
use lattice_node::{NodeHandle, NodeOptions, NodeRuntime};
use lattice_pairing::{Config, PeerPin, Role, load_or_create_identity, save_config};
use lattice_reliable_quic::QuicConn;

use super::{INCREMENT, counts, open, placement, shown, shown_count};
use crate::demo_worker::{NodeWorker, serve_node};
use crate::host::DeckHost;
use crate::link::{Connection, present};
use crate::startup;

/// Hang backstop of one wait, not a latency bound; a reconnect waits one
/// `REDIAL_INTERVAL` plus a handshake.
const DEADLINE: Duration = Duration::from_secs(30);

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
    deck: NodeHandle,
    worker: NodeWorker,
    worker_id: NodeId,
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
    let start = |dir: &Path, port| {
        NodeRuntime::start(&NodeOptions::new(
            dir.to_path_buf(),
            loopback(port),
            loopback(relay),
        ))
        .expect("start node")
    };
    let deck = start(dirs[0].path(), deck_port);
    let worker = serve_node(start(dirs[1].path(), worker_port), deck_id).expect("worker");
    Pair {
        _dirs: dirs,
        deck,
        worker,
        worker_id,
    }
}

/// An open deck window bound through `pair.deck` to the demo worker.
fn deck(pair: &Pair) -> (Entity<DeckHost<QuicConn>>, VisualTestContext) {
    let id = WorkerId::new(&pair.worker_id.to_hex()).expect("hex id fits");
    let host = DeckHost::new(id, "worker", RELAY_HOST).expect("deck host builds");
    open(host, startup::uplink(&pair.deck, pair.worker_id))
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
    let status = pair.deck.peer_status(pair.worker_id);
    let want = present(Connection::Open, status, RELAY_HOST);
    matches!(want, LinkState::Connected { .. }) && frame.title_bar().link() == Some(&want)
}

// R6.3: a deck session over a real node pair renders the demo, and an
// increment round-trips; the link shows the node's measured status.
#[test]
fn the_deck_over_a_node_pair_renders_the_demo_and_round_trips_an_increment() {
    let pair = pair();
    let (host, mut cx) = deck(&pair);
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
    let pair = pair();
    let (host, mut cx) = deck(&pair);
    wait("count-0", &host, &mut cx, counts("Count: 0"));
    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    wait("count-1", &host, &mut cx, counts("Count: 1"));

    pair.worker.kill_connection();
    let offline = wait("offline", &host, &mut cx, |frame| {
        matches!(placement(frame).link(), LinkState::Offline { .. })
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

#[test]
fn quitting_the_app_shuts_the_deck_node_down() {
    let Pair { deck, worker, .. } = pair();
    let status = deck.status_watch();
    let app = gpui::TestAppContext::single();
    app.update(|cx| startup::shut_down_on_quit(deck, cx));
    assert!(status.has_changed().is_ok(), "case=running");
    app.quit();
    assert!(status.has_changed().is_err(), "case=shut_down");
    drop(worker);
}
