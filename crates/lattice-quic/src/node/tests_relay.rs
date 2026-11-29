//! Harness tests through an in-process `RelayEngine` (12-node.md, rules 8–13 and
//! invariants 2–5, 11, 15; 10-netcore.md, invariant 13).

use super::harness::{Harness, relay_addr};
use super::tests::{A, B, LIMIT, conn, read, streams, write};
use super::{Cmd, ConnKey, Input, NewConn, NewStream, Signal, Value};
use lattice_relay_proto::{MsgKind, ProbeAnswer, RelayMsg, decode};
use lattice_transport::PathKind;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use std::time::Duration;

/// A dials B through relay `R` and B accepts.
pub(super) fn relay_connected(h: &mut Harness) -> (NewConn, NewConn) {
    h.run_for(Duration::from_millis(100));
    let peer = h.peers[B].id;
    let accept = h.cmd(B, Cmd::Accept);
    let dial = h.cmd(A, Cmd::Connect { peer });
    let a = conn(h.wait(A, dial, LIMIT));
    let b = conn(h.wait(B, accept, LIMIT));
    assert_eq!(a.path.kind(), PathKind::Relay);
    (a, b)
}

/// The datagrams side `i` sent from index `from` on, as (destination, message kind).
pub(super) fn sent_kinds(
    h: &Harness,
    i: usize,
    from: usize,
) -> Vec<(std::net::SocketAddr, Option<u8>)> {
    h.sent[i][from..]
        .iter()
        .map(|(to, b)| (*to, b.first().copied().filter(|k| *k < 0x40)))
        .collect()
}

pub(super) fn kind(k: MsgKind) -> Option<u8> {
    Some(k as u8)
}

/// Whether side `i` sees the other side as healthy.
pub(super) fn healthy(h: &Harness, i: usize) -> bool {
    let peer = h.peers[1 - i].id;
    h.peers[i].node.netcore.peer_state(peer).is_none_or(|s| s.0)
}

#[test]
fn two_nodes_echo_through_the_relay() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    assert_eq!(write(&mut h, B, sb, b"pong"), Some(Value::Done(Ok(()))));
    assert_eq!(read(&mut h, A, sa, 4), Ok(b"pong".to_vec()));
    assert!(
        h.sent[A].iter().all(|(to, _)| *to == relay_addr(0)),
        "every datagram via R"
    );
}

/// S1 end to end: a `NetworkChanged` sends a `REGISTER` at once, and its `REG_OK` ends the
/// round within one relay RTT (the cookie still holds).
#[test]
fn wifi_switch_reregisters_within_one_rtt() {
    let mut h = Harness::with_relay(0);
    relay_connected(&mut h);
    let before = h.sent[A].len();
    h.input(A, Input::NetworkChanged);
    let kinds = sent_kinds(&h, A, before);
    assert_eq!(kinds, [(relay_addr(0), kind(MsgKind::Register))], "at once");
    assert!(h.peers[A].node.netcore.in_round(relay_addr(0)));
    h.run_for(2 * h.delay);
    assert!(
        !h.peers[A].node.netcore.in_round(relay_addr(0)),
        "REG_OK within one RTT"
    );
}

/// Invariant 2: one side only receives a bulk stream for 60 s; its ACK-only packets never
/// make the sender unanswered, so it never stalls between bursts.
#[test]
fn an_ack_only_send_never_stalls() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    let burst = vec![3u8; 20_000];
    for _ in 0..15 {
        assert_eq!(write(&mut h, B, sb, &burst), Some(Value::Done(Ok(()))));
        assert_eq!(read(&mut h, A, sa, burst.len()), Ok(burst.clone()));
        for _ in 0..40 {
            h.run_for(Duration::from_millis(100));
            assert!(healthy(&h, A), "A stalled at {:?}", h.now);
        }
    }
}

/// Invariant 4: a poke makes each connection to the peer send an ack-eliciting packet.
#[test]
fn a_poke_pings_every_connection() {
    let mut h = Harness::with_relay(0);
    let (a, _) = relay_connected(&mut h);
    let peer = h.peers[B].id;
    let dial = h.cmd(
        A,
        Cmd::DialRelay {
            peer,
            via: None,
            limit: LIMIT,
        },
    );
    let second = conn(h.wait(A, dial, LIMIT));
    assert_ne!(second.key, a.key);
    h.run_for(Duration::from_millis(500));
    let n = h.peers[A].node.netcore.peer_state(peer);
    assert_eq!(n, Some((true, false)), "quiet and healthy");
    // A round's REG_OK pokes (10-netcore.md, rule 5).
    h.input(A, Input::NetworkChanged);
    let before = h.sent[A].len();
    h.run_for(2 * h.delay + Duration::from_millis(1));
    let sends = sent_kinds(&h, A, before)
        .iter()
        .filter(|(_, k)| *k == kind(MsgKind::Send))
        .count();
    assert!(sends >= 2, "one PING per connection, got {sends}");
    assert_eq!(
        h.peers[A].node.netcore.peer_state(peer).map(|s| s.1),
        Some(true)
    );
}

/// Invariant 15 (S1, S4): the deck's datagrams vanish for 20 s; after the network comes
/// back the same connection carries the bytes written meanwhile, in order.
#[test]
fn a_relay_outage_recovers_on_the_same_connection() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.drop_from = Some(A);
    h.drop_to = Some(A);
    assert_eq!(write(&mut h, A, sa, b"typed"), Some(Value::Done(Ok(()))));
    h.run_for(Duration::from_secs(20));
    assert!(!healthy(&h, A), "the deck stalled");
    h.drop_from = None;
    h.drop_to = None;
    h.input(A, Input::NetworkChanged);
    let start = h.now;
    assert_eq!(read(&mut h, B, sb, 5), Ok(b"typed".to_vec()));
    assert!(
        h.now - start < Duration::from_secs(1),
        "took {:?}",
        h.now - start
    );
    assert!(healthy(&h, A));
    assert_eq!(read_on(&mut h, b.key, sb), b.key, "same connection");
}

fn read_on(_h: &mut Harness, key: ConnKey, s: NewStream) -> ConnKey {
    assert_eq!(s.conn, key);
    key
}

/// Invariant 5 (S11): the worker streams at its congestion window when the deck's network
/// drops, and the deck holds typed input. After the deck re-registers, the deck's
/// retransmission ACKs the worker's newest packet and its data flows again, long before its
/// backed-off PTO (12-node.md › Busy peer).
///
/// RED on quinn-proto 0.11.19: with stream data pending and the window full, the sender
/// skips the whole data space, its ACK-only packet included (`connection/mod.rs:553–620`),
/// so the deck has nothing newer to ACK; the data flows again only on the sender's PTO,
/// about 6 s after a 20 s outage. See the TBD in 12-node.md › Busy peer.
#[test]
#[ignore = "TBD (12-node.md, Busy peer): quinn-proto sends no ACK-only packet while congestion blocked"]
fn a_busy_sender_recovers_on_the_peers_ack() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.drop_from = Some(A);
    h.drop_to = Some(A);
    let bulk = vec![5u8; 400_000];
    let w = h.cmd(
        B,
        Cmd::Write {
            conn: b.key,
            stream: sb.id,
            bytes: bulk.into(),
        },
    );
    h.run_for(Duration::from_secs(10));
    let typed = h.cmd(
        A,
        Cmd::Write {
            conn: a.key,
            stream: sa.id,
            bytes: b"typed".to_vec().into(),
        },
    );
    h.run_for(Duration::from_secs(10));
    h.drop_from = None;
    h.drop_to = None;
    h.input(A, Input::NetworkChanged);
    let start = h.now;
    let first = h.cmd(
        A,
        Cmd::Read {
            conn: a.key,
            stream: sa.id,
            max: 64 * 1024,
        },
    );
    let got = h.wait(A, first, Duration::from_secs(2));
    assert!(matches!(got, Some(Value::Read(Ok(Some(_))))), "got {got:?}");
    assert!(
        h.now - start < Duration::from_secs(1),
        "took {:?}",
        h.now - start
    );
    h.take(B, w);
    h.take(A, typed);
}

/// Rule 9: the relay probe goes out on the node's socket, and the relay's `COOKIE` answers
/// it there.
#[test]
fn a_relay_answers_the_probe_on_the_node_socket() {
    let mut h = Harness::with_relay(0);
    h.run_for(Duration::from_millis(100));
    let before = h.sent[A].len();
    let probe = h.cmd(
        A,
        Cmd::Probe {
            at: relay_addr(0),
            limit: LIMIT,
        },
    );
    let got = h.wait(A, probe, LIMIT);
    let relay_id = h.relays[0].home().relay_id().expect("pinned");
    assert_eq!(got, Some(Value::Probe(Some(ProbeAnswer::Relay(relay_id)))));
    let kinds = sent_kinds(&h, A, before);
    assert!(
        kinds.contains(&(relay_addr(0), kind(MsgKind::Register))),
        "the probe"
    );
}

/// Invariant 11, rules 8–9; specs/02-connectivity.md, rule 19a step 4: both race legs go out
/// on the node's one socket, and the losing leg stops at the win.
#[test]
fn one_socket_carries_both_race_legs() {
    let mut h = Harness::new();
    let (peer, at) = (h.peers[B].id, h.peers[B].addr);
    let before = h.sent[A].len();
    let _accept = h.cmd(B, Cmd::Accept);
    let probe = h.cmd(A, Cmd::Probe { at, limit: LIMIT });
    let direct = h.cmd(A, Cmd::DialAt { peer, addr: at });
    conn(h.wait(A, direct, LIMIT));
    let kinds = sent_kinds(&h, A, before);
    assert!(kinds.contains(&(at, kind(MsgKind::Register))), "the probe");
    assert!(
        kinds.iter().any(|(to, k)| *to == at && k.is_none()),
        "the QUIC Initial"
    );
    // The direct leg won: the race drops the probe's future.
    h.input(A, Input::Signal(Signal::Cancelled { call: probe }));
    assert_eq!(
        h.take(A, probe),
        Some(Value::Probe(None)),
        "every request gets a reply"
    );
    let won = h.sent[A].len();
    h.run_for(LIMIT);
    let late = sent_kinds(&h, A, won)
        .iter()
        .filter(|(_, k)| *k == kind(MsgKind::Register))
        .count();
    assert_eq!(late, 0, "no probe after the win");
}

#[test]
fn a_cookie_from_an_unprobed_address_is_dropped() {
    let mut h = Harness::with_relay(0);
    let probe = h.cmd(
        A,
        Cmd::Probe {
            at: relay_addr(7),
            limit: Duration::from_secs(1),
        },
    );
    let n = match &h.sent[A].last() {
        Some((_, b)) => match decode(b) {
            Ok(RelayMsg::Register { nonce, .. }) => nonce,
            other => panic!("want the probe, got {other:?}"),
        },
        None => panic!("nothing sent"),
    };
    let mut cookie = Vec::new();
    let relay_id = h.relays[0].home().relay_id();
    lattice_relay_proto::encode(
        &RelayMsg::Cookie {
            cookie: [1; 16],
            nonce: n,
            relay_id,
        },
        &mut cookie,
    );
    h.input(
        A,
        Input::Datagram {
            from: relay_addr(0),
            bytes: cookie.as_slice().into(),
        },
    );
    assert_eq!(
        h.take(A, probe),
        None,
        "from R, not from the probed address"
    );
    assert_eq!(
        h.wait(A, probe, Duration::from_secs(2)),
        Some(Value::Probe(None))
    );
}

proptest! {
    #![proptest_config(Config {
        cases: 16,
        rng_seed: RngSeed::Fixed(0x0a7e_5e17),
        ..Config::default()
    })]

    /// Invariant 3: every `SEND` goes through the route `NetCore` held when it was pulled,
    /// whatever the route changes between writes.
    #[test]
    fn packets_follow_the_cores_latest_route(moves in proptest::collection::vec(0u8..3, 1..12)) {
        let mut h = Harness::with_relay(1);
        let (a, b) = relay_connected(&mut h);
        let (sa, _) = streams(&mut h, a.key, b.key);
        let peer = h.peers[B].id;
        let x = relay_addr(1);
        let relay_id = h.relays[1].home().relay_id().expect("pinned");
        h.peers[A].node.netcore.acquire(x, relay_id).expect("free");
        h.run_for(Duration::from_millis(100));
        // Both registrations hold a token: every route is usable as set.
        let registered = h.peers[A].node.relay_statuses().iter().filter(|s| {
            matches!(s.registration(), lattice_transport::Registration::Registered { .. })
        }).count();
        prop_assert_eq!(registered, 2);
        for m in moves {
            let to = if m == 0 { x } else { relay_addr(0) };
            h.peers[A].node.netcore.set_route(peer, to);
            let want = Some(to);
            let before = h.sent[A].len();
            let w = h.cmd(A, Cmd::Write { conn: a.key, stream: sa.id, bytes: vec![1u8; 3000].into() });
            for (dest, k) in sent_kinds(&h, A, before) {
                if k == kind(MsgKind::Send) {
                    prop_assert_eq!(Some(dest), want);
                }
            }
            h.take(A, w);
            h.run_for(Duration::from_millis(50));
        }
    }
}
