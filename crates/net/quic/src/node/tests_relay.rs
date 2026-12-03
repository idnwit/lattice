//! Harness tests through an in-process `MemRelay` (12-node.md, rules 8–13 and invariants
//! 2, 4, 5, 15; 15-link.md, rules 15–19).

use super::harness::{Harness, relay_addr};
use super::tests::{A, B, connect, read, streams, write};
use super::tests_lifecycle::crossed;
use super::{ConnKey, Input};
use crate::msg::{Cmd, NewConn, NewStream, Value};
use lattice_link::harness::frames;
use lattice_transport::PathKind;
use std::net::SocketAddr;
use std::time::Duration;

/// A reaches B through relay `R`, dials it, and B accepts.
pub(super) fn relay_connected(h: &mut Harness) -> (NewConn, NewConn) {
    h.run_for(Duration::from_millis(100));
    let (a, b) = connect(h, A, B);
    assert_eq!(a.link.path().kind(), PathKind::Relay);
    (a, b)
}

/// The QUIC packet in a `SEND`, if `bytes` is one; link frames (`0x33`–`0x37`) are not.
pub(super) fn quic_in_send(bytes: &[u8]) -> Option<&[u8]> {
    let quic = frames::inner(bytes);
    (frames::is_send(bytes) && quic.first().is_some_and(|k| *k >= 0x40)).then_some(quic)
}

/// The destinations of the QUIC packets in `SEND`s side `i` sent from index `from` on.
pub(super) fn quic_sends(h: &Harness, i: usize, from: usize) -> Vec<SocketAddr> {
    h.sent[i][from..]
        .iter()
        .filter(|(_, b)| quic_in_send(b).is_some())
        .map(|(to, _)| *to)
        .collect()
}

/// Whether side `i`'s link sees the other side as healthy.
pub(super) fn healthy(h: &Harness, i: usize) -> bool {
    let link = &h.peers[i].node.link;
    let peer = link.peer_of(&h.peers[1 - i].id).expect("a link peer");
    link.status(peer).is_none_or(|s| s.healthy())
}

/// Invariant 2: one side only receives a bulk stream for 60 s, so it sends ACK-only
/// packets or nothing; its peer answers pings, so it never stalls between bursts.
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
    h.run_for(Duration::from_millis(100));
    let [dialed, inbound, _, _] = crossed(&mut h);
    assert_ne!(dialed.key, inbound.key);
    h.run_for(Duration::from_millis(500));
    assert!(healthy(&h, A), "quiet and healthy");
    // A `REG_OK` pokes the peers routed through its relay (13-path-control.md, rule 19).
    h.input(A, Input::NetworkChanged);
    let before = h.sent[A].len();
    h.run_for(2 * h.delay + Duration::from_millis(1));
    let sends = quic_sends(&h, A, before).len();
    assert!(sends >= 2, "one PING per connection, got {sends}");
}

/// Invariant 15, scenario S4: the deck's datagrams vanish for 20 s; after the network
/// comes back the same connection carries the bytes written meanwhile, in order.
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

/// Invariant 5, scenario S11: the worker streams at its congestion window when the deck's
/// network drops, and the deck holds typed input. When the worker's first `PONG` shows
/// the deck back, it fires its backed-off PTO at once (the warp, 12-node.md › Busy peer);
/// the probes pass its window, the deck's ACK of them makes it declare its lost packets
/// lost, and its data flows again within the S11 TTR. Without the warp: 8.13 s (its PTO).
#[test]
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
    let got = h.wait_read(A, sa, Duration::from_secs(30));
    assert!(matches!(got, Some(Ok(Some(_)))), "got {got:?}");
    let ttr = h.now - start;
    // 1.1 s here: the worker heals at its next tick (≤ 1 s), then a few relay RTTs.
    assert!(ttr <= Duration::from_secs(2), "S11 TTR {ttr:?}");
    h.take(B, w);
    h.take(A, typed);
}

/// 01-transport.md, Path invariant 5; 15-link.md, rule 17: every QUIC packet to a relay
/// peer goes in a `SEND` to the relay its session runs on, never raw to the peer.
#[test]
fn quic_to_a_relay_peer_goes_through_its_relay() {
    let mut h = Harness::with_relay(1);
    let (a, b) = relay_connected(&mut h);
    let before = h.sent[A].len();
    let (sa, _) = streams(&mut h, a.key, b.key);
    assert_eq!(
        write(&mut h, A, sa, &[1u8; 3000]),
        Some(Value::Done(Ok(())))
    );
    let to_b = h.peers[B].addr;
    let sent = &h.sent[A][before..];
    assert!(sent.iter().all(|(to, _)| *to != to_b), "nothing raw to B");
    let sends = quic_sends(&h, A, before);
    assert!(!sends.is_empty());
    assert!(sends.iter().all(|to| *to == relay_addr(0)), "{sends:?}");
}
