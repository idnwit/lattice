#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

use lattice_link_contract::{Chain, NodeId, PeerAddr};
use lattice_node::{
    MAX_CONSECUTIVE_BAD_STREAMS, NodeHandle, NodeIncoming, NodeOpError, NodeOptions, NodeRuntime,
};
use lattice_pairing::{Config, PeerPin, Role, load_or_create_identity, save_config};
use lattice_reliable_contract::{ReliableConn, ReliableSendStream};
use lattice_reliable_quic::{QuicConn, QuicSendStream};
use lattice_rpc::{MethodRouter, RpcConn, RpcError};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

/// Hang backstop for one loopback operation, not a latency bound.
const OP_DEADLINE: Duration = Duration::from_secs(10);

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn free_ports<const N: usize>() -> [u16; N] {
    let sockets: Vec<UdpSocket> = (0..N)
        .map(|_| UdpSocket::bind(loopback(0)).expect("reserve udp port"))
        .collect();
    let ports: Vec<u16> = sockets
        .iter()
        .map(|socket| socket.local_addr().expect("reserved local addr").port())
        .collect();
    ports.try_into().expect("exact port count")
}

/// Polls a future on this thread until ready or `limit` elapses; the node
/// owner thread makes the progress.
fn wait<F: Future>(future: F, limit: Duration) -> Option<F::Output> {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    let started = Instant::now();
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return Some(output);
        }
        if started.elapsed() >= limit {
            return None;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

/// One node directory pinning exactly `peers`, each at its loopback port.
fn write_config(dir: &Path, peers: &[(NodeId, u16)]) {
    let mut config = Config::new(Role::Deck, Vec::new(), None).expect("valid deck config");
    for (peer, port) in peers {
        let chain = Chain::direct(loopback(*port));
        let pin = PeerPin::new(*peer, None, vec![PeerAddr::new(*peer, chain)]).expect("pin");
        config.upsert_peer(pin).expect("pin usable");
    }
    save_config(dir, &config).expect("write config");
}

struct Pair {
    _dirs: [tempfile::TempDir; 2],
    dialer: NodeHandle,
    acceptor: NodeHandle,
    dialer_id: NodeId,
    acceptor_id: NodeId,
    dialer_port: u16,
}

/// Starts a dialer and an acceptor; the acceptor pins the dialer only when
/// `paired` is true, otherwise it pins an unrelated peer.
fn pair(paired: bool) -> Pair {
    let dirs = [
        tempfile::tempdir().expect("dialer dir"),
        tempfile::tempdir().expect("acceptor dir"),
    ];
    let dialer_id = load_or_create_identity(dirs[0].path())
        .expect("dialer identity")
        .node_id();
    let acceptor_id = load_or_create_identity(dirs[1].path())
        .expect("acceptor identity")
        .node_id();
    let [dialer_port, acceptor_port, relay, other_port] = free_ports();
    write_config(dirs[0].path(), &[(acceptor_id, acceptor_port)]);
    let trusted = if paired {
        dialer_id
    } else {
        lattice_identity::NodeKey::from_seed([77; 32]).node_id()
    };
    let trusted_port = if paired { dialer_port } else { other_port };
    write_config(dirs[1].path(), &[(trusted, trusted_port)]);
    let start = |dir: &Path, port| {
        NodeRuntime::start(&NodeOptions::new(
            dir.to_path_buf(),
            loopback(port),
            loopback(relay),
        ))
        .expect("start node")
    };
    let dialer = start(dirs[0].path(), dialer_port);
    let acceptor = start(dirs[1].path(), acceptor_port);
    Pair {
        _dirs: dirs,
        dialer,
        acceptor,
        dialer_id,
        acceptor_id,
        dialer_port,
    }
}

fn ping_router() -> MethodRouter<QuicSendStream> {
    let mut router = MethodRouter::new();
    router.register_unary_typed("node.ping", |n: u32| async move {
        Ok::<u32, RpcError>(n.wrapping_add(1))
    });
    router
}

#[test]
fn a_paired_peer_is_accepted_with_its_identity_and_served_end_to_end() {
    let mut pair = pair(true);
    let mut incoming = pair.acceptor.incoming().expect("take incoming");
    assert!(
        matches!(pair.acceptor.incoming(), Err(NodeOpError::Taken)),
        "case=single_consumer"
    );
    let conn = pair
        .dialer
        .connect_with_timeout(pair.acceptor_id, OP_DEADLINE)
        .expect("dial paired acceptor");
    let (peer, mut accepted) = wait(incoming.next(), OP_DEADLINE)
        .expect("accept in time")
        .expect("paired peer accepted");
    assert_eq!(peer, pair.dialer_id, "case=peer_identity");
    assert_eq!(accepted.remote_id(), pair.dialer_id, "case=conn_identity");
    let mut streams = accepted.incoming().expect("take connection streams");
    assert!(
        matches!(accepted.incoming(), Err(NodeOpError::Taken)),
        "case=single_consumer_per_connection"
    );
    let server = thread::spawn(move || {
        let Some(Some(NodeIncoming::Call(call))) = wait(streams.next(), OP_DEADLINE) else {
            panic!("expected one call");
        };
        assert_eq!(call.method(), "node.ping", "case=method_before_request");
        wait(ping_router().dispatch(call), OP_DEADLINE)
            .expect("dispatch in time")
            .expect("served");
    });
    let answer: u32 = conn
        .unary_call_with_timeout("node.ping", &41_u32, OP_DEADLINE)
        .expect("rpc over accepted connection");
    assert_eq!(answer, 42, "case=served_rpc");
    server.join().expect("server thread");
    pair.dialer.shutdown().expect("dialer shutdown");
    pair.acceptor.shutdown().expect("acceptor shutdown");
    assert!(
        matches!(wait(incoming.next(), OP_DEADLINE), Some(None)),
        "case=stream_ends_after_shutdown"
    );
}

#[test]
fn an_unpaired_peer_is_never_yielded() {
    let mut pair = pair(false);
    let mut incoming = pair.acceptor.incoming().expect("take incoming");
    let dial = pair
        .dialer
        .connect_with_timeout(pair.acceptor_id, Duration::from_secs(2));
    assert!(dial.is_err(), "case=dial_refused");
    assert!(
        wait(incoming.next(), Duration::from_millis(200)).is_none(),
        "case=nothing_yielded"
    );
    pair.dialer.shutdown().expect("dialer shutdown");
    pair.acceptor.shutdown().expect("acceptor shutdown");
}

// The inbound second gate follows the owner's live pin set, not merely the
// startup snapshot taken before `Incoming` was created.
#[test]
fn a_live_pinned_peer_is_accepted_by_an_existing_incoming_stream() {
    let mut pair = pair(false);
    let mut incoming = pair.acceptor.incoming().expect("take incoming");
    pair.acceptor
        .live_pin(
            pair.dialer_id,
            vec![Chain::direct(loopback(pair.dialer_port))],
        )
        .expect("live pin accepted");
    let _conn = pair
        .dialer
        .connect_with_timeout(pair.acceptor_id, OP_DEADLINE)
        .expect("dial live-pinned acceptor");
    let accepted = wait(incoming.next(), OP_DEADLINE)
        .expect("accept in time")
        .map(|(peer, _conn)| peer);
    assert_eq!(accepted, Some(pair.dialer_id), "case=live_pin_dynamic");
    pair.dialer.shutdown().expect("dialer shutdown");
    pair.acceptor.shutdown().expect("acceptor shutdown");
}

#[test]
fn a_cancelled_next_loses_no_connection() {
    let mut pair = pair(true);
    let mut incoming = pair.acceptor.incoming().expect("take incoming");
    assert!(
        wait(incoming.next(), Duration::from_millis(20)).is_none(),
        "case=cancelled_while_waiting"
    );
    let _conn = pair
        .dialer
        .connect_with_timeout(pair.acceptor_id, OP_DEADLINE)
        .expect("dial paired acceptor");
    let accepted = wait(incoming.next(), OP_DEADLINE).expect("accept after cancel");
    assert_eq!(
        accepted.map(|(peer, _conn)| peer),
        Some(pair.dialer_id),
        "case=connection_kept"
    );
    pair.dialer.shutdown().expect("dialer shutdown");
    pair.acceptor.shutdown().expect("acceptor shutdown");
}

/// Retention itself is proven RED-first by the `Retained` unit test; over
/// real QUIC an idle cancel cannot land inside the header read.
#[test]
fn a_cancelled_stream_next_loses_no_call() {
    let mut pair = pair(true);
    let mut incoming = pair.acceptor.incoming().expect("take incoming");
    let conn = pair
        .dialer
        .connect_with_timeout(pair.acceptor_id, OP_DEADLINE)
        .expect("dial paired acceptor");
    let (_peer, mut accepted) = wait(incoming.next(), OP_DEADLINE)
        .expect("accept in time")
        .expect("paired peer accepted");
    let mut streams = accepted.incoming().expect("take connection streams");
    assert!(
        wait(streams.next(), Duration::from_millis(20)).is_none(),
        "case=cancelled_while_waiting"
    );
    let caller = thread::spawn(move || {
        conn.unary_call_with_timeout::<_, u32>("node.ping", &1_u32, OP_DEADLINE)
            .expect("call answered")
    });
    let Some(Some(NodeIncoming::Call(call))) = wait(streams.next(), OP_DEADLINE) else {
        panic!("call lost after a cancelled next");
    };
    wait(ping_router().dispatch(call), OP_DEADLINE)
        .expect("dispatch in time")
        .expect("served");
    assert_eq!(caller.join().expect("caller thread"), 2, "case=served");
    pair.dialer.shutdown().expect("dialer shutdown");
    pair.acceptor.shutdown().expect("acceptor shutdown");
}

/// Waits for the dialer's view of the acceptor to satisfy `done`.
fn wait_status(pair: &Pair, done: impl Fn(&lattice_node::PeerStatus) -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < OP_DEADLINE {
        if pair
            .dialer
            .peer_status(pair.acceptor_id)
            .is_some_and(|status| done(&status))
        {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

// CX-68: the published status carries the selected path's measured RTT.
#[test]
fn peer_status_reports_the_measured_rtt_once_up() {
    let mut pair = pair(true);
    let _conn = pair
        .dialer
        .connect_with_timeout(pair.acceptor_id, OP_DEADLINE)
        .expect("dial paired acceptor");
    let measured = wait_status(&pair, |status| {
        status.state == Some(lattice_link_contract::PeerState::Up) && status.rtt.is_some()
    });
    assert!(
        measured,
        "case=rtt_published status={:?}",
        pair.dialer.peer_status(pair.acceptor_id)
    );
    pair.dialer.shutdown().expect("dialer shutdown");
    pair.acceptor.shutdown().expect("acceptor shutdown");
}

// RL-27 through the node: after the acceptor closes, the dialer's next
// connect waits for the transport's re-dial and returns the new connection.
#[test]
fn the_async_dialer_returns_the_redialed_connection_after_a_close() {
    let mut pair = pair(true);
    let mut incoming = pair.acceptor.incoming().expect("take incoming");
    let dialer = pair.dialer.dialer();
    let first = wait(dialer.connect(pair.acceptor_id), OP_DEADLINE)
        .expect("dial in time")
        .expect("dial paired acceptor")
        .into_rpc();
    let (_peer, accepted) = wait(incoming.next(), OP_DEADLINE)
        .expect("accept in time")
        .expect("first accepted");
    accepted.close(lattice_reliable_contract::CloseReason::Done);
    assert!(
        wait(first.accept(), OP_DEADLINE).is_some_and(|accepted| accepted.is_err()),
        "case=first_closed"
    );
    let again = wait(dialer.connect(pair.acceptor_id), OP_DEADLINE)
        .expect("re-dial in time")
        .expect("re-dialed connection");
    assert_eq!(again.remote_id(), pair.acceptor_id, "case=same_peer");
    let (peer, _second) = wait(incoming.next(), OP_DEADLINE)
        .expect("second accept in time")
        .expect("re-dial accepted");
    assert_eq!(peer, pair.dialer_id, "case=redialed_by_dialer");
    pair.dialer.shutdown().expect("dialer shutdown");
    pair.acceptor.shutdown().expect("acceptor shutdown");
}

/// Opens a raw stream on `dialed`, writes `bytes`, and ends it by `reset`
/// or finish.
fn send_raw_stream(dialed: &RpcConn<QuicConn>, bytes: &[u8], reset: bool) {
    let (mut send, _recv) = wait(dialed.conn().open_bi(), OP_DEADLINE)
        .expect("open in time")
        .expect("open");
    wait(send.write_all(bytes), OP_DEADLINE)
        .expect("write in time")
        .expect("write");
    if reset {
        send.reset().expect("reset");
    } else {
        send.finish().expect("finish");
    }
}

/// An unknown channel id, a malformed header, an oversize frame, a truncated
/// frame, and a stream reset before its header.
const BAD_STREAMS: [(&[u8], bool); 5] = [
    (&[0, 0, 0, 2, 1, 99], false),
    (&[0, 0, 0, 1, 0xff], false),
    (&[0xff, 0xff, 0xff, 0xff], false),
    (&[0, 0, 0, 9, 1], false),
    (&[0, 0], true),
];

fn dial(pair: &mut Pair) -> (RpcConn<QuicConn>, lattice_node::NodeConnIncoming) {
    let mut incoming = pair.acceptor.incoming().expect("take incoming");
    let conn = pair
        .dialer
        .connect_with_timeout(pair.acceptor_id, OP_DEADLINE)
        .expect("dial paired acceptor");
    let (_, mut accepted) = wait(incoming.next(), OP_DEADLINE)
        .expect("accept in time")
        .expect("paired peer accepted");
    let streams = accepted.incoming().expect("streams");
    // The acceptor's handle must outlive the streams under test.
    std::mem::forget(accepted);
    (conn.into_rpc(), streams)
}

#[test]
fn a_bad_stream_fails_alone_and_accepting_goes_on_rpc_38() {
    let mut pair = pair(true);
    let (dialed, mut streams) = dial(&mut pair);
    for (bytes, reset) in BAD_STREAMS {
        send_raw_stream(&dialed, bytes, reset);
    }
    let _call = wait(dialed.open_call("node.ping"), OP_DEADLINE)
        .expect("open in time")
        .expect("open call");
    let next = wait(streams.next(), OP_DEADLINE).expect("accept in time");
    assert!(
        matches!(next, Some(NodeIncoming::Call(ref call)) if call.method() == "node.ping"),
        "case=call-after-bad-streams got_some={}",
        next.is_some()
    );
}

#[test]
fn bad_streams_in_a_row_close_the_connection_rpc_39() {
    let mut pair = pair(true);
    let (dialed, mut streams) = dial(&mut pair);
    for _ in 0..MAX_CONSECUTIVE_BAD_STREAMS {
        send_raw_stream(&dialed, &[0, 0, 0, 1, 0xff], false);
    }
    let next = wait(streams.next(), OP_DEADLINE).expect("ended in time");
    assert!(next.is_none(), "case=flood-ends-accepting");
    let closed = wait(dialed.conn().accept_bi(), OP_DEADLINE).expect("closed in time");
    assert!(closed.is_err(), "case=peer-sees-close");
}
