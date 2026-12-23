#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use bytes::Bytes;
use ed25519_dalek::{Signer as _, SigningKey};
use lattice_link_contract::{
    Chain, LinkError, LinkInput, LinkOutput, MAX_DATAGRAM, NodeId, PathKind, PeerLink, PeerState,
};
use lattice_reliable_contract::{
    ReliableConn, ReliableRecvStream, ReliableSendStream, ReliableTransport,
};
use lattice_reliable_quic::{
    ALPN, HANDSHAKE_TIMEOUT, IDLE_TIMEOUT, KEEPALIVE_INTERVAL, MAX_STREAMS, QuicIdentity,
    REDIAL_INTERVAL, ReliableQuic, WakeFn,
};
use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

#[derive(Debug)]
struct MemoryLink {
    id: NodeId,
    pinned: BTreeSet<NodeId>,
    outbox: VecDeque<(NodeId, Bytes)>,
    inbox: VecDeque<(NodeId, Bytes)>,
    inputs: Vec<LinkInput>,
}

impl MemoryLink {
    fn new(id: NodeId) -> Self {
        Self {
            id,
            pinned: BTreeSet::new(),
            outbox: VecDeque::new(),
            inbox: VecDeque::new(),
            inputs: Vec::new(),
        }
    }

    fn take_out(&mut self) -> Option<(NodeId, Bytes)> {
        self.outbox.pop_front()
    }

    fn deliver(&mut self, peer: NodeId, bytes: Bytes) {
        self.inbox.push_back((peer, bytes));
    }
}

impl PeerLink for MemoryLink {
    fn local_id(&self) -> NodeId {
        self.id
    }

    fn pin(&mut self, _now: Duration, peer: NodeId) -> Result<(), LinkError> {
        self.pinned.insert(peer);
        Ok(())
    }

    fn unpin(&mut self, _now: Duration, peer: NodeId) {
        self.pinned.remove(&peer);
    }

    fn is_pinned(&self, peer: NodeId) -> bool {
        self.pinned.contains(&peer)
    }

    fn add_chains(
        &mut self,
        _now: Duration,
        _peer: NodeId,
        _chains: &[Chain],
    ) -> Result<(), LinkError> {
        Ok(())
    }

    fn remove_peer(&mut self, _now: Duration, _peer: NodeId) {}

    fn send(&mut self, _now: Duration, peer: NodeId, bytes: &[u8]) {
        if self.pinned.contains(&peer) {
            self.outbox.push_back((peer, Bytes::copy_from_slice(bytes)));
        }
    }

    fn path(&self, _peer: NodeId) -> Option<PathKind> {
        None
    }

    fn state(&self, _peer: NodeId) -> Option<PeerState> {
        None
    }

    fn rtt(&self, _peer: NodeId) -> Option<Duration> {
        None
    }

    fn handle(&mut self, _now: Duration, input: LinkInput) {
        self.inputs.push(input);
    }

    fn poll_output(&mut self) -> Option<LinkOutput> {
        self.inbox
            .pop_front()
            .map(|(peer, bytes)| LinkOutput::Datagram { peer, bytes })
    }

    fn deadline(&self) -> Option<Duration> {
        None
    }
}

fn waker() -> Waker {
    Waker::noop().clone()
}

fn poll_once<F: Future + ?Sized>(future: &mut Pin<Box<F>>) -> Poll<F::Output> {
    let waker = waker();
    let mut cx = Context::from_waker(&waker);
    future.as_mut().poll(&mut cx)
}

fn identity(seed: u8) -> (QuicIdentity, NodeId) {
    let key = SigningKey::from_bytes(&[seed; 32]);
    let node = NodeId::from_bytes(key.verifying_key().to_bytes());
    (
        QuicIdentity::new(node, Arc::new(move |msg| key.sign(msg).to_bytes())),
        node,
    )
}

fn node(seed: u8, epoch: Instant) -> (ReliableQuic<MemoryLink>, NodeId) {
    let (id, node) = identity(seed);
    (
        ReliableQuic::with_identity(MemoryLink::new(node), id, epoch).expect("valid identity"),
        node,
    )
}

fn transfer(a: &mut ReliableQuic<MemoryLink>, b: &mut ReliableQuic<MemoryLink>) -> bool {
    let a_id = a.local_id();
    let b_id = b.local_id();
    let mut moved = false;
    while let Some((to, bytes)) = a.link_mut().take_out() {
        assert_eq!(bytes[0] & 0x40, 0x40, "case=a_fixed_bit");
        assert!(bytes.len() <= MAX_DATAGRAM, "case=a_size");
        if to == b_id {
            b.link_mut().deliver(a_id, bytes);
            moved = true;
        }
    }
    while let Some((to, bytes)) = b.link_mut().take_out() {
        assert_eq!(bytes[0] & 0x40, 0x40, "case=b_fixed_bit");
        assert!(bytes.len() <= MAX_DATAGRAM, "case=b_size");
        if to == a_id {
            a.link_mut().deliver(b_id, bytes);
            moved = true;
        }
    }
    moved
}

fn pump_pair(
    a: &mut ReliableQuic<MemoryLink>,
    b: &mut ReliableQuic<MemoryLink>,
    now: Duration,
    rounds: usize,
) {
    for _ in 0..rounds {
        a.drive(now);
        b.drive(now);
        transfer(a, b);
    }
    a.drive(now);
    b.drive(now);
}

fn run_pair<F: Future>(
    future: F,
    a: &mut ReliableQuic<MemoryLink>,
    b: &mut ReliableQuic<MemoryLink>,
    now: &mut Duration,
) -> F::Output {
    let mut future = Box::pin(future);
    for _ in 0..200 {
        if let Poll::Ready(value) = poll_once(&mut future) {
            return value;
        }
        *now = now.saturating_add(Duration::from_millis(20));
        pump_pair(a, b, *now, 2);
    }
    panic!("pair future did not complete");
}

fn pair(
    seed_a: u8,
    seed_b: u8,
) -> (
    ReliableQuic<MemoryLink>,
    ReliableQuic<MemoryLink>,
    NodeId,
    NodeId,
) {
    let epoch = Instant::now();
    let (mut a, a_id) = node(seed_a, epoch);
    let (mut b, b_id) = node(seed_b, epoch);
    a.link_mut().pin(Duration::ZERO, b_id).unwrap();
    b.link_mut().pin(Duration::ZERO, a_id).unwrap();
    (a, b, a_id, b_id)
}

#[test]
fn constructor_rejects_an_identity_mismatched_link() {
    let (quic_identity, _id) = identity(17);
    let (_other, other_id) = identity(18);
    let result =
        ReliableQuic::with_identity(MemoryLink::new(other_id), quic_identity, Instant::now());
    assert!(
        matches!(result, Err(lattice_reliable_contract::ReliableError::Auth)),
        "case=constructor_identity"
    );
}

/// An accepted facade command ends the owner's activity sleep; the owner never
/// waits out its timeout to see a command.
///
/// The sleep timeout is far longer than the assertion limit, so only the wake
/// signal can end the wait in time. No latency is measured: the limit is a
/// discriminator between "woken" and "slept the full timeout".
#[test]
fn an_accepted_command_wakes_the_owner_activity_sleep() {
    const SLEEP: Duration = Duration::from_secs(60);
    const WOKEN_WITHIN: Duration = Duration::from_secs(30);
    let (a, _a_id) = node(19, Instant::now());
    let (_b, b_id) = identity(20);

    let idle = Duration::from_millis(20);
    let started = Instant::now();
    a.wait_for_command_activity(idle);
    assert!(started.elapsed() >= idle, "case=idle_sleep_waits");

    let handle = a.handle();
    let submitter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        let mut connect = Box::pin(handle.connect(b_id));
        assert!(poll_once(&mut connect).is_pending(), "case=command_queued");
    });
    let started = Instant::now();
    a.wait_for_command_activity(SLEEP);
    let slept = started.elapsed();
    submitter.join().expect("submitter thread");
    assert!(
        slept < WOKEN_WITHIN,
        "case=command_wakes_owner slept_ms={}",
        slept.as_millis()
    );
}

/// A transport whose wake hook counts rings into a bounded channel.
fn woken_node(seed: u8) -> (ReliableQuic<MemoryLink>, std::sync::mpsc::Receiver<()>) {
    let (id, node) = identity(seed);
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let wake: WakeFn = Arc::new(move || {
        // A full ring buffer already proves a ring; more are not needed.
        let _ignored = tx.try_send(());
    });
    let quic =
        ReliableQuic::with_identity_and_wake(MemoryLink::new(node), id, Instant::now(), wake)
            .expect("valid identity");
    (quic, rx)
}

// LD-13: an owner blocked on its own readiness source sees commands at once.
#[test]
fn an_accepted_command_rings_the_wake_hook() {
    let (a, rings) = woken_node(21);
    let (_b, b_id) = identity(22);
    assert!(rings.try_recv().is_err(), "case=no_ring_when_idle");
    let handle = a.handle();
    let mut connect = Box::pin(handle.connect(b_id));
    assert!(poll_once(&mut connect).is_pending(), "case=command_queued");
    assert!(rings.try_recv().is_ok(), "case=command_rings");
}

// LD-13: a network change is out-of-band, yet it must not wait for a timer.
#[test]
fn a_network_change_rings_the_wake_hook() {
    let (a, rings) = woken_node(23);
    a.handle().network_changed();
    assert!(rings.try_recv().is_ok(), "case=handle_rings");
    a.network_changed();
    assert!(rings.try_recv().is_ok(), "case=owner_rings");
}

#[test]
fn exported_spec_constants_are_stable() {
    assert_eq!(ALPN, b"lattice/1", "case=alpn");
    assert_eq!(HANDSHAKE_TIMEOUT, Duration::from_secs(10), "case=handshake");
    assert_eq!(REDIAL_INTERVAL, Duration::from_secs(1), "case=redial");
    assert_eq!(KEEPALIVE_INTERVAL, Duration::from_secs(5), "case=keepalive");
    assert_eq!(IDLE_TIMEOUT, Duration::from_secs(120), "case=idle");
    assert_eq!(MAX_STREAMS, 128, "case=streams");
}

#[test]
fn handshake_echo_both_directions_finish_and_reset() {
    let (mut a, mut b, _a_id, b_id) = pair(1, 2);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();

    let conn_a = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    assert_eq!(conn_a.remote_id(), b_id, "case=connect_remote");
    let (accepted, conn_b) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept");
    assert_eq!(accepted, a.local_id(), "case=accept_peer");

    let (mut a_send, mut a_recv) =
        run_pair(conn_a.open_bi(), &mut a, &mut b, &mut now).expect("open");
    // QUIC has no empty-stream announcement: the peer learns of the stream
    // when its first frame carries data, finish, or reset.
    run_pair(a_send.write_all(b"hello"), &mut a, &mut b, &mut now).expect("write_ab");
    let (mut b_send, mut b_recv) =
        run_pair(conn_b.accept_bi(), &mut a, &mut b, &mut now).expect("accept_bi");
    let mut buf = [0; 32];
    let n = run_pair(b_recv.read(&mut buf), &mut a, &mut b, &mut now)
        .expect("read_ab")
        .expect("some_ab");
    assert_eq!(&buf[..n], b"hello", "case=echo_ab");

    run_pair(b_send.write_all(b"world"), &mut a, &mut b, &mut now).expect("write_ba");
    let n = run_pair(a_recv.read(&mut buf), &mut a, &mut b, &mut now)
        .expect("read_ba")
        .expect("some_ba");
    assert_eq!(&buf[..n], b"world", "case=echo_ba");

    a_send.finish().expect("finish");
    let end = run_pair(b_recv.read(&mut buf), &mut a, &mut b, &mut now).expect("read_finish");
    assert_eq!(end, None, "case=finish_eof");
    let end_again =
        run_pair(b_recv.read(&mut buf), &mut a, &mut b, &mut now).expect("read_finish_again");
    assert_eq!(end_again, None, "case=finish_eof_repeat");

    let (mut c_send, c_recv) =
        run_pair(conn_a.open_bi(), &mut a, &mut b, &mut now).expect("open_reset");
    run_pair(c_send.write_all(b"drop"), &mut a, &mut b, &mut now).expect("write_reset");
    let (_bs, mut br) =
        run_pair(conn_b.accept_bi(), &mut a, &mut b, &mut now).expect("accept_reset");
    c_send.reset().expect("reset");
    assert_eq!(
        c_send.finish(),
        Err(lattice_reliable_contract::ReliableError::Closed),
        "case=double_end"
    );
    let first = run_pair(br.read(&mut buf), &mut a, &mut b, &mut now);
    if first == Ok(Some(4)) {
        assert_eq!(&buf[..4], b"drop", "case=reset_prefix");
        let outcome = run_pair(br.read(&mut buf), &mut a, &mut b, &mut now);
        assert_eq!(
            outcome,
            Err(lattice_reliable_contract::ReliableError::Closed),
            "case=peer_reset"
        );
    } else {
        assert_eq!(
            first,
            Err(lattice_reliable_contract::ReliableError::Closed),
            "case=peer_reset_immediate"
        );
    }
    let _ = c_recv;
}

#[test]
fn self_connect_is_refused_and_unpinned_times_out() {
    let epoch = Instant::now();
    let (mut a, a_id) = node(3, epoch);
    let (_id, b_id) = identity(4);
    let h = a.handle();
    assert!(
        matches!(
            futures_poll_once_connect(&h, a_id),
            Some(Err(lattice_reliable_contract::ReliableError::Refused))
        ),
        "case=self"
    );
    a.drive(Duration::ZERO);
    assert!(a.link_mut().take_out().is_none(), "case=self_no_network");

    let mut now = Duration::ZERO;
    let connect = h.connect(b_id);
    let mut connect = Box::pin(connect);
    assert!(poll_once(&mut connect).is_pending(), "case=pending");
    for _ in 0..60 {
        now = now.saturating_add(Duration::from_millis(200));
        a.drive(now);
        if let Poll::Ready(result) = poll_once(&mut connect) {
            assert!(
                matches!(
                    result,
                    Err(lattice_reliable_contract::ReliableError::Unreachable)
                ),
                "case=timeout"
            );
            return;
        }
    }
    panic!("unpinned handshake never timed out");
}

fn futures_poll_once_connect(
    h: &lattice_reliable_quic::ReliableQuicHandle,
    peer: NodeId,
) -> Option<Result<lattice_reliable_quic::QuicConn, lattice_reliable_contract::ReliableError>> {
    let mut future = Box::pin(h.connect(peer));
    match poll_once(&mut future) {
        Poll::Ready(result) => Some(result),
        Poll::Pending => None,
    }
}

#[test]
fn repeated_connect_reuses_the_single_connection() {
    let (mut a, mut b, _a_id, b_id) = pair(14, 15);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let first = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("first_connect");
    let second = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("second_connect");
    assert_eq!(first.remote_id(), second.remote_id(), "case=same_peer");
    let (_peer, _inbound) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("one_accept");

    let mut second_accept = Box::pin(hb.accept());
    assert!(
        poll_once(&mut second_accept).is_pending(),
        "case=accept_waiting"
    );
    for _ in 0..10 {
        now = now.saturating_add(Duration::from_millis(20));
        pump_pair(&mut a, &mut b, now, 1);
        assert!(
            poll_once(&mut second_accept).is_pending(),
            "case=no_duplicate"
        );
    }
}

#[test]
fn simultaneous_dial_resolves_to_one_usable_connection() {
    let (mut a, mut b, a_id, b_id) = pair(1, 2);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let mut fa = Box::pin(ha.connect(b_id));
    let mut fb = Box::pin(hb.connect(a_id));
    let mut done_a = None;
    let mut done_b = None;
    let (ra, rb) = loop {
        if done_a.is_none()
            && let Poll::Ready(result) = poll_once(&mut fa)
        {
            done_a = Some(result);
        }
        if done_b.is_none()
            && let Poll::Ready(result) = poll_once(&mut fb)
        {
            done_b = Some(result);
        }
        if done_a.is_some() && done_b.is_some() {
            let Some(ra) = done_a.take() else {
                unreachable!()
            };
            let Some(rb) = done_b.take() else {
                unreachable!()
            };
            break (ra, rb);
        }
        now = now.saturating_add(Duration::from_millis(20));
        pump_pair(&mut a, &mut b, now, 2);
        if now > Duration::from_secs(5) {
            panic!("simultaneous dial did not complete");
        }
    };
    let ca = ra.expect("a connect");
    let cb = rb.expect("b connect");
    assert_eq!(ca.remote_id(), b_id, "case=a_peer");
    assert_eq!(cb.remote_id(), a_id, "case=b_peer");

    // Whichever duplicate survived, the handles returned by the resolution carry streams.
    let (mut send, _recv) =
        run_pair(ca.open_bi(), &mut a, &mut b, &mut now).expect("open_after_resolution");
    run_pair(send.write_all(b"winner"), &mut a, &mut b, &mut now).expect("write_after_resolution");
    let (_bs, mut br) =
        run_pair(cb.accept_bi(), &mut a, &mut b, &mut now).expect("accept_after_resolution");
    let mut buf = [0; 16];
    let n = run_pair(br.read(&mut buf), &mut a, &mut b, &mut now)
        .expect("read_after_resolution")
        .expect("some_after_resolution");
    assert_eq!(&buf[..n], b"winner", "case=winner_stream");
}

// RL-28: a dialer that forgot its connection (restart, long silence) dials
// again while the acceptor still holds the old one. The new one must win for
// either `peer_id` order; keeping the old one would refuse every re-dial until
// the acceptor's idle timeout.
#[test]
fn a_new_connection_from_the_same_dialer_replaces_the_old_one() {
    let mut orders = BTreeSet::new();
    for (dialer, acceptor) in [(1, 2), (2, 1)] {
        let (mut a, mut b, a_id, b_id) = pair(dialer, acceptor);
        orders.insert(a_id < b_id);
        let mut now = Duration::ZERO;
        let first = a.handle();
        let _forgotten =
            run_pair(first.connect(b_id), &mut a, &mut b, &mut now).expect("first connect");
        let accept = b.handle();
        let (_, old) = run_pair(accept.accept(), &mut a, &mut b, &mut now).expect("first accept");

        let (mut a, _) = node(dialer, Instant::now());
        a.link_mut().pin(Duration::ZERO, b_id).unwrap();
        let again = a.handle();
        let conn = run_pair(again.connect(b_id), &mut a, &mut b, &mut now).expect("second connect");
        let (_, accepted) =
            run_pair(accept.accept(), &mut a, &mut b, &mut now).expect("second accept");
        assert!(
            run_pair(old.open_bi(), &mut a, &mut b, &mut now).is_err(),
            "case=old_closed a_first={}",
            a_id < b_id
        );
        let (mut send, _recv) =
            run_pair(conn.open_bi(), &mut a, &mut b, &mut now).expect("open on the new one");
        run_pair(send.write_all(b"back"), &mut a, &mut b, &mut now).expect("write");
        let (_send, mut recv) =
            run_pair(accepted.accept_bi(), &mut a, &mut b, &mut now).expect("accept stream");
        let mut buf = [0; 8];
        let n = run_pair(recv.read(&mut buf), &mut a, &mut b, &mut now)
            .expect("read")
            .expect("bytes");
        assert_eq!(
            &buf[..n],
            b"back",
            "case=new_carries a_first={}",
            a_id < b_id
        );
    }
    assert_eq!(orders.len(), 2, "both peer_id orders are covered");
}

// RL-27: a second connect during an in-flight dial resolves with the
// connection the duplicate resolution keeps, on both sides.
#[test]
fn a_second_connect_during_a_simultaneous_dial_resolves() {
    let (mut a, mut b, a_id, b_id) = pair(1, 2);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let mut futures = [
        Box::pin(ha.connect(b_id)),
        Box::pin(hb.connect(a_id)),
        Box::pin(ha.connect(b_id)),
        Box::pin(hb.connect(a_id)),
    ];
    let mut done: [Option<_>; 4] = [None, None, None, None];
    while done.iter().any(Option::is_none) {
        for (future, slot) in futures.iter_mut().zip(done.iter_mut()) {
            if slot.is_none()
                && let Poll::Ready(result) = poll_once(future)
            {
                *slot = Some(result);
            }
        }
        now = now.saturating_add(Duration::from_millis(20));
        pump_pair(&mut a, &mut b, now, 2);
        assert!(now <= Duration::from_secs(5), "case=connects_hang");
    }
    for (index, result) in done.into_iter().flatten().enumerate() {
        assert!(result.is_ok(), "case=connect_{index}_ok");
    }
}

// RL-27: connects that join a first dial share its outcome.
#[test]
fn connects_joining_a_failed_first_dial_all_fail_unreachable() {
    let (mut a, _b, _a_id, b_id) = pair(27, 28);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let mut first = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut first).is_pending(), "case=dialing");
    a.drive(now);
    let mut second = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut second).is_pending(), "case=joined");
    drive_alone(&mut a, &mut now, HANDSHAKE_TIMEOUT.saturating_mul(2));
    for (name, future) in [("first", &mut first), ("second", &mut second)] {
        assert!(
            matches!(
                poll_once(future),
                Poll::Ready(Err(lattice_reliable_contract::ReliableError::Unreachable))
            ),
            "case={name}_unreachable"
        );
    }
}

fn transfer_force(a: &mut ReliableQuic<MemoryLink>, b: &mut ReliableQuic<MemoryLink>) {
    let a_id = a.local_id();
    let b_id = b.local_id();
    while let Some((to, bytes)) = a.link_mut().take_out() {
        b.link_mut().deliver(to, bytes);
    }
    while let Some((to, bytes)) = b.link_mut().take_out() {
        a.link_mut().deliver(to, bytes);
    }
    let _ = (a_id, b_id);
}

#[test]
fn tls_identity_mismatch_maps_to_auth() {
    let epoch = Instant::now();
    let (mut a, _a_id) = node(5, epoch);
    let (mut b, _b_id) = node(6, epoch);
    let (_c_identity, c_id) = identity(7);
    // The harness deliberately misattributes B's datagrams as C. A real PeerLink
    // must never do this; the test proves QUIC catches it if the invariant breaks.
    a.link_mut().pin(Duration::ZERO, c_id).unwrap();
    b.link_mut().pin(Duration::ZERO, c_id).unwrap();
    let h = a.handle();
    let mut now = Duration::ZERO;
    let mut connect = Box::pin(h.connect(c_id));
    for _ in 0..200 {
        if let Poll::Ready(result) = poll_once(&mut connect) {
            assert!(
                matches!(result, Err(lattice_reliable_contract::ReliableError::Auth)),
                "case=auth"
            );
            return;
        }
        now = now.saturating_add(Duration::from_millis(20));
        a.drive(now);
        b.drive(now);
        transfer_force(&mut a, &mut b);
    }
    panic!("misattributed handshake did not finish");
}

fn transfer_with_server_misattribution(
    a: &mut ReliableQuic<MemoryLink>,
    c: &mut ReliableQuic<MemoryLink>,
    c_id: NodeId,
    wrong_id: NodeId,
) {
    while let Some((to, bytes)) = a.link_mut().take_out() {
        if to == c_id {
            c.link_mut().deliver(wrong_id, bytes);
        }
    }
    while let Some((to, bytes)) = c.link_mut().take_out() {
        if to == wrong_id {
            a.link_mut().deliver(c_id, bytes);
        }
    }
}

fn pump_misattributed(
    a: &mut ReliableQuic<MemoryLink>,
    c: &mut ReliableQuic<MemoryLink>,
    now: &mut Duration,
    c_id: NodeId,
    wrong_id: NodeId,
) {
    *now = now.saturating_add(Duration::from_millis(20));
    a.drive(*now);
    c.drive(*now);
    transfer_with_server_misattribution(a, c, c_id, wrong_id);
}

#[test]
fn post_handshake_tls_identity_must_match_link_attribution() {
    let epoch = Instant::now();
    let (mut a, _a_id) = node(20, epoch);
    let (mut c, c_id) = node(21, epoch);
    let (_wrong_identity, wrong_id) = identity(22);
    a.link_mut().pin(Duration::ZERO, c_id).unwrap();
    c.link_mut().pin(Duration::ZERO, wrong_id).unwrap();
    let ha = a.handle();
    let hc = c.handle();
    let mut now = Duration::ZERO;
    let mut connect = Box::pin(ha.connect(c_id));
    let mut accept = Box::pin(hc.accept());
    assert!(poll_once(&mut accept).is_pending(), "case=accept_waiting");
    let mut connected = None;

    for _ in 0..240 {
        if connected.is_none()
            && let Poll::Ready(result) = poll_once(&mut connect)
        {
            connected = Some(result);
        }
        pump_misattributed(&mut a, &mut c, &mut now, c_id, wrong_id);
        if connected.is_some() {
            break;
        }
    }
    assert!(
        poll_once(&mut accept).is_pending(),
        "case=no_misattributed_accept"
    );
    let Some(result) = connected else {
        panic!("misattributed post-handshake identity did not finish");
    };
    let conn = match result {
        Ok(conn) => conn,
        Err(error) => {
            assert_eq!(
                error,
                lattice_reliable_contract::ReliableError::Auth,
                "case=post_handshake_connect_auth"
            );
            return;
        }
    };
    for _ in 0..80 {
        pump_misattributed(&mut a, &mut c, &mut now, c_id, wrong_id);
    }
    let mut open = Box::pin(conn.open_bi());
    for _ in 0..20 {
        if let Poll::Ready(result) = poll_once(&mut open) {
            assert!(result.is_err(), "case=post_handshake_conn_fails");
            return;
        }
        pump_misattributed(&mut a, &mut c, &mut now, c_id, wrong_id);
    }
    panic!("post-handshake identity close did not reach the client");
}

#[test]
fn dialer_redials_after_established_connection_drops() {
    let (mut a, mut b, _a_id, b_id) = pair(8, 9);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let ca = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    let (_peer, cb) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept");
    cb.close(lattice_reliable_contract::CloseReason::Done);
    // Let the close reach A, then let REDIAL_INTERVAL expire and the new handshake run.
    for _ in 0..120 {
        now = now.saturating_add(Duration::from_millis(50));
        pump_pair(&mut a, &mut b, now, 1);
    }
    let (_peer, _cb2) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("redial_accept");
    assert_eq!(ca.remote_id(), b_id, "case=original_peer");
}

/// Drives only `a`, so nothing reaches its peer, for `span`.
fn drive_alone(a: &mut ReliableQuic<MemoryLink>, now: &mut Duration, span: Duration) {
    let end = now.saturating_add(span);
    while *now < end {
        *now = now.saturating_add(Duration::from_millis(100));
        a.drive(*now);
        while a.link_mut().take_out().is_some() {}
    }
}

// RL-15: a dial that fails `Unreachable` is re-dialed without another connect.
#[test]
fn an_unreachable_dial_is_redialed_until_the_peer_answers() {
    let (mut a, mut b, _a_id, b_id) = pair(21, 22);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let mut connect = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut connect).is_pending(), "case=dialing");
    drive_alone(&mut a, &mut now, HANDSHAKE_TIMEOUT.saturating_mul(2));
    assert!(
        matches!(
            poll_once(&mut connect),
            Poll::Ready(Err(lattice_reliable_contract::ReliableError::Unreachable))
        ),
        "case=first_dial_unreachable"
    );
    let (peer, _conn) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("redial_accept");
    assert_eq!(peer, a.local_id(), "case=redialed_by_a");
}

// RL-27: connect under re-dial waits past `HANDSHAKE_TIMEOUT` for the re-dial.
#[test]
fn connect_under_redial_waits_for_the_redialed_connection() {
    let (mut a, mut b, _a_id, b_id) = pair(23, 24);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let _first = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    let (_peer, cb) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept");
    cb.close(lattice_reliable_contract::CloseReason::Done);
    for _ in 0..5 {
        now = now.saturating_add(Duration::from_millis(20));
        pump_pair(&mut a, &mut b, now, 1);
    }
    let mut again = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut again).is_pending(), "case=submitted");
    drive_alone(&mut a, &mut now, HANDSHAKE_TIMEOUT.saturating_mul(2));
    assert!(poll_once(&mut again).is_pending(), "case=waits_for_redial");
    let conn = run_pair(again, &mut a, &mut b, &mut now).expect("redialed");
    assert_eq!(conn.remote_id(), b_id, "case=redialed_peer");
    let (_peer, _cb2) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("redial_accept");
}

// RL-25: shutdown fails a connect that waits for a re-dial.
#[test]
fn shutdown_fails_a_connect_waiting_for_a_redial() {
    let (mut a, mut b, _a_id, b_id) = pair(25, 26);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let mut connect = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut connect).is_pending(), "case=dialing");
    drive_alone(&mut a, &mut now, HANDSHAKE_TIMEOUT.saturating_mul(2));
    assert!(poll_once(&mut connect).is_ready(), "case=first_dial_done");
    let mut waiting = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut waiting).is_pending(), "case=waiting");
    a.drive(now);
    let mut shutdown = Box::pin(ha.shutdown());
    assert!(
        poll_once(&mut shutdown).is_pending(),
        "case=shutdown_queued"
    );
    pump_pair(&mut a, &mut b, now, 1);
    assert!(
        matches!(
            poll_once(&mut waiting),
            Poll::Ready(Err(lattice_reliable_contract::ReliableError::Closed))
        ),
        "case=waiter_closed"
    );
}

// Stream semantics of 02-reliable.md: a dropped pending read consumes no
// bytes; the next read on the stream returns them.
#[test]
fn a_dropped_read_loses_no_bytes() {
    let (mut a, mut b, _a_id, b_id) = pair(27, 28);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let conn_a = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    let (_peer, conn_b) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept");
    let (mut a_send, _a_recv) = run_pair(conn_a.open_bi(), &mut a, &mut b, &mut now).expect("open");
    run_pair(a_send.write_all(b"kept"), &mut a, &mut b, &mut now).expect("write");
    let (_b_send, mut b_recv) =
        run_pair(conn_b.accept_bi(), &mut a, &mut b, &mut now).expect("accept_bi");
    let mut buf = [0; 16];
    {
        let mut dropped = Box::pin(b_recv.read(&mut buf));
        assert!(poll_once(&mut dropped).is_pending(), "case=read_submitted");
    }
    pump_pair(&mut a, &mut b, now, 4);
    let n = run_pair(b_recv.read(&mut buf), &mut a, &mut b, &mut now)
        .expect("read")
        .expect("bytes");
    assert_eq!(&buf[..n], b"kept", "case=bytes_kept");
}

#[test]
fn reliable_bytes_survive_deterministic_datagram_loss() {
    let (mut a, mut b, _a_id, b_id) = pair(12, 13);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let conn_a = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    let (_peer, conn_b) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept");
    let (mut send, _recv) = run_pair(conn_a.open_bi(), &mut a, &mut b, &mut now).expect("open");

    let mut write = Box::pin(send.write_all(b"lost-but-retransmitted"));
    assert!(poll_once(&mut write).is_pending(), "case=write_sent");
    a.drive(now);
    let mut dropped = 0;
    while let Some((_to, _bytes)) = a.link_mut().take_out() {
        dropped += 1;
    }
    assert!(dropped > 0, "case=dropped_data_flight");
    assert!(poll_once(&mut write).is_ready(), "case=write_local_done");

    let (_send_b, mut recv_b) =
        run_pair(conn_b.accept_bi(), &mut a, &mut b, &mut now).expect("accept_after_loss");
    let mut buf = [0; 64];
    let n = run_pair(recv_b.read(&mut buf), &mut a, &mut b, &mut now)
        .expect("read_after_loss")
        .expect("some_after_loss");
    assert_eq!(&buf[..n], b"lost-but-retransmitted", "case=retransmitted");
}

#[test]
fn network_changed_is_forwarded_to_the_peer_link() {
    let epoch = Instant::now();
    let (mut a, _a_id) = node(16, epoch);
    let h = a.handle();
    h.network_changed();
    a.drive(Duration::ZERO);
    assert!(
        a.link().inputs.contains(&LinkInput::NetworkChanged),
        "case=network_changed"
    );
}

#[test]
fn network_changed_survives_a_full_command_channel() {
    let epoch = Instant::now();
    let (mut a, _a_id) = node(16, epoch);
    let h = a.handle();
    // Saturate the bounded command channel (capacity 64) with pending accepts.
    // A channel-based notification would be dropped here; the coalesced signal
    // must still reach the peer link on the next drive.
    let mut pending = Vec::new();
    for _ in 0..64 {
        let mut accept = Box::pin(h.accept());
        assert!(poll_once(&mut accept).is_pending(), "case=accept_queued");
        pending.push(accept);
    }
    h.network_changed();
    ReliableTransport::network_changed(&a);
    a.drive(Duration::ZERO);
    assert!(
        a.link().inputs.contains(&LinkInput::NetworkChanged),
        "case=delivered_despite_full_channel"
    );
    drop(pending);
}

#[test]
fn shutdown_fails_pending_connect_and_accept() {
    let epoch = Instant::now();
    let (mut a, _a_id) = node(10, epoch);
    let (_id, b_id) = identity(11);
    let h = a.handle();
    let mut connect = Box::pin(h.connect(b_id));
    let mut accept = Box::pin(h.accept());
    let mut shutdown = Box::pin(h.shutdown());
    assert!(poll_once(&mut connect).is_pending(), "case=connect_pending");
    assert!(poll_once(&mut accept).is_pending(), "case=accept_pending");
    assert!(
        poll_once(&mut shutdown).is_pending(),
        "case=shutdown_pending"
    );

    let mut connect_done = None;
    let mut accept_done = None;
    let mut shutdown_done = false;
    let mut now = Duration::ZERO;
    for _ in 0..100 {
        a.drive(now);
        if connect_done.is_none()
            && let Poll::Ready(result) = poll_once(&mut connect)
        {
            connect_done = Some(result);
        }
        if accept_done.is_none()
            && let Poll::Ready(result) = poll_once(&mut accept)
        {
            accept_done = Some(result);
        }
        if !shutdown_done && let Poll::Ready(()) = poll_once(&mut shutdown) {
            shutdown_done = true;
        }
        if connect_done.is_some() && accept_done.is_some() && shutdown_done {
            break;
        }
        now = now.saturating_add(Duration::from_millis(50));
    }
    assert!(
        matches!(
            connect_done,
            Some(Err(lattice_reliable_contract::ReliableError::Closed))
        ),
        "case=connect_closed"
    );
    assert!(
        matches!(
            accept_done,
            Some(Err(lattice_reliable_contract::ReliableError::Closed))
        ),
        "case=accept_closed"
    );
    assert!(shutdown_done, "case=shutdown_done");
}

/// A dropped accept future never consumes a connection: the next accept
/// receives it, and the cancelled waiter is skipped.
#[test]
fn a_cancelled_accept_loses_no_connection() {
    let (mut a, mut b, a_id, b_id) = pair(12, 13);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let mut cancelled = Box::pin(hb.accept());
    assert!(poll_once(&mut cancelled).is_pending(), "case=registered");
    pump_pair(&mut a, &mut b, now, 1);
    drop(cancelled);
    let _conn = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    let (peer, _accepted) =
        run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept after cancel");
    assert_eq!(peer, a_id, "case=connection_kept");
}

/// A waiter dropped after the owner already handed it a connection, but
/// before it read the hand-off, returns that connection to the next accept.
#[test]
fn an_accept_cancelled_after_hand_off_loses_no_connection() {
    let (mut a, mut b, a_id, b_id) = pair(14, 15);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let mut cancelled = Box::pin(hb.accept());
    assert!(poll_once(&mut cancelled).is_pending(), "case=registered");
    let _conn = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    pump_pair(&mut a, &mut b, now, 2);
    drop(cancelled);
    let (peer, _accepted) =
        run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept after hand-off");
    assert_eq!(peer, a_id, "case=connection_returned");
}

fn assert_stream_and_conn_closed(
    a: &mut ReliableQuic<MemoryLink>,
    now: Duration,
    conn_a: &lattice_reliable_quic::QuicConn,
    a_send: &mut lattice_reliable_quic::QuicSendStream,
    a_recv: &mut lattice_reliable_quic::QuicRecvStream,
) {
    let mut after_open = Box::pin(conn_a.open_bi());
    assert!(poll_once(&mut after_open).is_pending(), "case=open_queued");
    a.drive(now);
    assert_eq!(
        poll_once(&mut after_open).map(|r| r.map(|_| ())),
        Poll::Ready(Err(lattice_reliable_contract::ReliableError::Closed)),
        "case=open_bi_closed"
    );
    let mut after_write = Box::pin(a_send.write_all(b"after"));
    assert!(
        poll_once(&mut after_write).is_pending(),
        "case=write_queued"
    );
    a.drive(now);
    assert_eq!(
        poll_once(&mut after_write),
        Poll::Ready(Err(lattice_reliable_contract::ReliableError::Closed)),
        "case=write_after_unpin_closed"
    );
    let mut buf = [0; 16];
    let mut after_read = Box::pin(a_recv.read(&mut buf));
    assert!(poll_once(&mut after_read).is_pending(), "case=read_queued");
    a.drive(now);
    assert_eq!(
        poll_once(&mut after_read),
        Poll::Ready(Err(lattice_reliable_contract::ReliableError::Closed)),
        "case=read_after_unpin_closed"
    );
}

// RL-7, RL-26: unpinning a peer with an established QUIC connection closes it
// immediately (open streams fail/reset) and stops any re-dialing.
#[test]
fn unpin_closes_active_quic_connection_and_stops_redial() {
    let (mut a, mut b, _a_id, b_id) = pair(29, 30);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let conn_a = run_pair(ha.connect(b_id), &mut a, &mut b, &mut now).expect("connect");
    let (_peer, conn_b) = run_pair(hb.accept(), &mut a, &mut b, &mut now).expect("accept");

    let (mut a_send, mut a_recv) =
        run_pair(conn_a.open_bi(), &mut a, &mut b, &mut now).expect("open_bi");
    run_pair(a_send.write_all(b"ping"), &mut a, &mut b, &mut now).expect("write_before");
    let (_b_send, mut b_recv) =
        run_pair(conn_b.accept_bi(), &mut a, &mut b, &mut now).expect("accept_bi");
    let mut buf = [0; 16];
    let n = run_pair(b_recv.read(&mut buf), &mut a, &mut b, &mut now)
        .expect("read_before")
        .expect("bytes_before");
    assert_eq!(&buf[..n], b"ping", "case=stream_established");

    let mut pending_read = Box::pin(a_recv.read(&mut buf));
    assert!(
        poll_once(&mut pending_read).is_pending(),
        "case=read_waiting"
    );

    // Unpin B on A, then drive A once: the active connection and open streams fail immediately.
    a.link_mut().unpin(now, b_id);
    a.drive(now);
    assert_eq!(
        poll_once(&mut pending_read),
        Poll::Ready(Err(lattice_reliable_contract::ReliableError::Closed)),
        "case=pending_read_closed"
    );
    drop(pending_read);
    assert_stream_and_conn_closed(&mut a, now, &conn_a, &mut a_send, &mut a_recv);

    // No re-dial occurs even if A advances well past REDIAL_INTERVAL and even
    // if A later re-pins B.
    let mut accept_next = Box::pin(hb.accept());
    assert!(poll_once(&mut accept_next).is_pending(), "case=accept_idle");
    for _ in 0..30 {
        now = now.saturating_add(Duration::from_millis(100));
        pump_pair(&mut a, &mut b, now, 1);
        assert!(
            a.link_mut().take_out().is_none(),
            "case=no_redial_datagrams"
        );
        assert!(
            poll_once(&mut accept_next).is_pending(),
            "case=no_redial_accept"
        );
    }
    a.link_mut().pin(now, b_id).expect("repin");
    for _ in 0..20 {
        now = now.saturating_add(Duration::from_millis(100));
        pump_pair(&mut a, &mut b, now, 1);
        assert!(
            poll_once(&mut accept_next).is_pending(),
            "case=repin_does_not_revive_redial"
        );
    }
}

// RL-7, RL-26: unpinning a peer under re-dial stops re-dialing and fails waiting connects.
#[test]
fn unpin_stops_pending_redial_and_fails_waiters() {
    let (mut a, mut b, _a_id, b_id) = pair(31, 32);
    let mut now = Duration::ZERO;
    let ha = a.handle();
    let hb = b.handle();
    let mut first = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut first).is_pending(), "case=dialing");
    drive_alone(&mut a, &mut now, HANDSHAKE_TIMEOUT.saturating_mul(2));
    assert!(
        matches!(
            poll_once(&mut first),
            Poll::Ready(Err(lattice_reliable_contract::ReliableError::Unreachable))
        ),
        "case=first_unreachable"
    );

    let mut waiting = Box::pin(ha.connect(b_id));
    assert!(poll_once(&mut waiting).is_pending(), "case=waiting_redial");
    a.drive(now);
    assert!(a.deadline().is_some(), "case=redial_scheduled");

    a.link_mut().unpin(now, b_id);
    a.drive(now);
    assert!(
        matches!(
            poll_once(&mut waiting),
            Poll::Ready(Err(lattice_reliable_contract::ReliableError::Closed))
        ),
        "case=redial_waiter_closed"
    );

    let mut accept_next = Box::pin(hb.accept());
    for _ in 0..30 {
        now = now.saturating_add(Duration::from_millis(100));
        pump_pair(&mut a, &mut b, now, 1);
        assert!(
            poll_once(&mut accept_next).is_pending(),
            "case=no_redial_after_unpin"
        );
    }
}
