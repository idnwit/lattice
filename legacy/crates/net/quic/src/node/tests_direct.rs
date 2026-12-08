//! Harness tests of direct paths under QUIC (D64 step 7; 13-path-control.md, rules 21–36
//! and invariants 6, 7, 10, 11; 16-link-handshake.md, rules 23, 37, 40): two nodes behind
//! simulated NATs start on the relay, punch to a direct path, fall back to the relay when it
//! dies and return when it heals. QUIC sees one peer address throughout.

use super::harness::Harness;
use super::tests::{A, B, read, streams, write};
use super::tests_relay::{quic_in_send, relay_connected};
use super::{ConnKey, Input};
use crate::msg::{NewStream, Value};
use lattice_link::harness::Mapping;
use lattice_transport::PathKind;
use std::time::Duration;

const SEC: Duration = Duration::from_secs(1);
/// One punch round per peer at most this often (13-path-control.md, rule 30).
const ROUND_GAP: Duration = Duration::from_secs(30);

/// Two relay-mode sides behind NATs with `mapping`, connected through the relay.
fn natted(mapping: Mapping) -> (Harness, ConnKey, ConnKey) {
    let mut h = Harness::with_relay(0);
    h.behind_nat(A, mapping);
    h.behind_nat(B, mapping);
    let (a, b) = relay_connected(&mut h);
    (h, a.key, b.key)
}

/// The kind of path side `i` sends on to the other side.
fn kind(h: &Harness, i: usize) -> PathKind {
    let link = &h.peers[i].node.link;
    let peer = link.peer_of(&h.peers[1 - i].id).expect("a link peer");
    link.status(peer).expect("a status").path().kind()
}

/// Steps until both sides send on `want`, at most `limit`; the time it took.
fn until_kind(h: &mut Harness, want: PathKind, limit: Duration) -> Duration {
    let start = h.now;
    while kind(h, A) != want || kind(h, B) != want {
        h.run_for(Duration::from_millis(50));
        assert!(h.now - start <= limit, "not {want:?} within {limit:?}");
    }
    h.now - start
}

/// QUIC packets side `i` sent raw to the other side's NAT from index `from` on.
fn raw_quic(h: &Harness, i: usize, from: usize) -> usize {
    let to = h.public_ip(1 - i);
    h.sent[i][from..]
        .iter()
        .filter(|(t, b)| t.ip() == to && b.first().is_some_and(|k| *k >= 0x40))
        .count()
}

/// QUIC packets side `i` sent in relay `SEND`s from index `from` on.
fn relayed_quic(h: &Harness, i: usize, from: usize) -> usize {
    h.sent[i][from..]
        .iter()
        .filter(|(_, b)| quic_in_send(b).is_some())
        .count()
}

/// `msg` from A to B and back on the stream pair: the app session works.
fn echo(h: &mut Harness, sa: NewStream, sb: NewStream, msg: &[u8]) {
    assert_eq!(write(h, A, sa, msg), Some(Value::Done(Ok(()))));
    assert_eq!(read(h, B, sb, msg.len()), Ok(msg.to_vec()));
    assert_eq!(write(h, B, sb, msg), Some(Value::Done(Ok(()))));
    assert_eq!(read(h, A, sa, msg.len()), Ok(msg.to_vec()));
}

/// The connection each side holds never ended and is still the one it opened.
fn same_connection(h: &Harness, a: ConnKey, b: ConnKey) {
    for (i, key) in [(A, a), (B, b)] {
        assert!(h.peers[i].node.conns.contains_key(&key), "case={i}: gone");
        let ended = h.peers[i].shown.get(&key).and_then(|s| s.ended.clone());
        assert_eq!(ended, None, "case={i}");
        assert_eq!(h.peers[i].forgot, 0, "case={i}");
    }
}

/// Invariant 10 (first half): two port-preserving NATs on the relay punch to a direct path
/// within a round; QUIC packets then go raw to the peer's NAT.
#[test]
fn two_relay_nodes_punch_to_a_direct_path() {
    let (mut h, a, b) = natted(Mapping::PortPreserving);
    assert_eq!(kind(&h, A), PathKind::Relay);
    let took = until_kind(&mut h, PathKind::Direct, 5 * SEC);
    assert!(took <= 3 * SEC, "direct after {took:?}");
    let (sa, sb) = streams(&mut h, a, b);
    let mark = [h.sent[A].len(), h.sent[B].len()];
    echo(&mut h, sa, sb, b"direct");
    assert!(raw_quic(&h, A, mark[0]) > 0 && raw_quic(&h, B, mark[1]) > 0);
    assert_eq!(
        relayed_quic(&h, A, mark[0]) + relayed_quic(&h, B, mark[1]),
        0
    );
}

/// Rule 30, Limitations 9: per-destination NATs never get a direct path; the relay keeps
/// carrying the session.
#[test]
fn per_destination_nats_stay_on_the_relay() {
    let (mut h, a, b) = natted(Mapping::PerDestination);
    h.run_for(40 * SEC);
    assert_eq!(
        (kind(&h, A), kind(&h, B)),
        (PathKind::Relay, PathKind::Relay)
    );
    let (sa, sb) = streams(&mut h, a, b);
    echo(&mut h, sa, sb, b"relayed");
    same_connection(&h, a, b);
}

/// The goal of D64 step 7, scenario S9 and invariant 10: relay first, then punched direct;
/// the direct path dies and the relay takes over; it heals and the pair returns to direct.
/// The app session (one QUIC connection and its stream) works in every phase.
#[test]
fn losing_the_direct_path_falls_back_to_relay_without_dropping_the_session() {
    let (mut h, a, b) = natted(Mapping::PortPreserving);
    let (sa, sb) = streams(&mut h, a, b);
    echo(&mut h, sa, sb, b"on the relay");
    until_kind(&mut h, PathKind::Direct, 5 * SEC);
    echo(&mut h, sa, sb, b"punched");
    // The direct path dies: the relay carries the stream within 3 s (S9).
    h.cut = Some((h.public_ip(A), h.public_ip(B)));
    let mark = h.sent[A].len();
    assert_eq!(write(&mut h, A, sa, b"typed"), Some(Value::Done(Ok(()))));
    let took = until_kind(&mut h, PathKind::Relay, 4 * SEC);
    assert!(took <= 3 * SEC, "S9: failover after {took:?}");
    assert_eq!(read(&mut h, B, sb, 5), Ok(b"typed".to_vec()));
    assert!(relayed_quic(&h, A, mark) > 0, "the relay carried it");
    echo(&mut h, sa, sb, b"fell back");
    // It heals: the next round (30 s after the last) punches again.
    h.cut = None;
    until_kind(&mut h, PathKind::Direct, ROUND_GAP + 5 * SEC);
    let mark = h.sent[A].len();
    echo(&mut h, sa, sb, b"direct again");
    assert!(raw_quic(&h, A, mark) > 0);
    same_connection(&h, a, b);
}

/// Invariant 11: a port-preserving NAT that reboots while the direct path is down maps the
/// same port again; the next round returns the pair to direct, on the same connection.
#[test]
fn a_port_preserving_nat_reset_returns_to_direct() {
    let (mut h, a, b) = natted(Mapping::PortPreserving);
    let (sa, sb) = streams(&mut h, a, b);
    until_kind(&mut h, PathKind::Direct, 5 * SEC);
    h.cut = Some((h.public_ip(A), h.public_ip(B)));
    h.reset_nat(B);
    until_kind(&mut h, PathKind::Relay, 4 * SEC);
    echo(&mut h, sa, sb, b"relay");
    h.cut = None;
    until_kind(&mut h, PathKind::Direct, ROUND_GAP + 5 * SEC);
    echo(&mut h, sa, sb, b"direct");
    same_connection(&h, a, b);
}

/// Invariant 6 (rule 25): a switch never resets quinn's RTT estimate to `initial_rtt`; the
/// connection's RTT follows the new path's.
#[test]
fn a_switch_keeps_quinns_rtt() {
    let (mut h, a, b) = natted(Mapping::PortPreserving);
    let (sa, sb) = streams(&mut h, a, b);
    let rtt = |h: &Harness| {
        let c = h.peers[A].node.conns.get(&a).expect("live");
        c.quinn.as_ref().map(|(_, q)| q.rtt()).expect("quinn")
    };
    echo(&mut h, sa, sb, b"warm");
    let relayed = rtt(&h);
    until_kind(&mut h, PathKind::Direct, 5 * SEC);
    for _ in 0..5 {
        echo(&mut h, sa, sb, b"x");
        h.run_for(SEC);
    }
    let direct = rtt(&h);
    // quinn's initial RTT is 333 ms; the relay round trip 40 ms, the direct one 20 ms.
    assert!(
        relayed < Duration::from_millis(100),
        "relay rtt {relayed:?}"
    );
    assert!(direct < relayed, "rtt {relayed:?} → {direct:?}");
}

/// Invariant 7: an address that answers pings but was never in the peer's session list
/// never carries QUIC: a raw `PONG`-shaped datagram from it changes nothing.
#[test]
fn an_injected_candidate_answering_pings_never_carries_quic() {
    let (mut h, a, b) = natted(Mapping::PerDestination);
    let (sa, sb) = streams(&mut h, a, b);
    h.run_for(6 * SEC);
    let fake = std::net::SocketAddr::from(([198, 51, 100, 9], 4000));
    // Anything the attacker can send is outside the session: plain records and QUIC.
    for bytes in [
        vec![0x37, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![0x40; 40],
        vec![0x04; 30],
    ] {
        let bytes = bytes::BytesMut::from(&bytes[..]);
        h.input(B, Input::Datagram { from: fake, bytes });
    }
    let mark = h.sent[B].len();
    echo(&mut h, sa, sb, b"still relayed");
    h.run_for(5 * SEC);
    assert!(h.sent[B][mark..].iter().all(|(to, _)| *to != fake));
    assert_eq!(kind(&h, B), PathKind::Relay);
}

/// 16-link-handshake.md, rules 23, 40: the worker restarts on a punched path. The deck's
/// `INIT` raw on the direct path is refused (no connected peer there yet), so the session
/// comes back through the relay, and a new connection works.
#[test]
fn a_restart_on_a_punched_path_recovers_through_the_relay() {
    let (mut h, a, b) = natted(Mapping::PortPreserving);
    until_kind(&mut h, PathKind::Direct, 5 * SEC);
    let _ = (a, b);
    h.restart(B);
    h.run_for(5 * SEC);
    let (a2, b2) = super::tests::connect(&mut h, A, B);
    let (sa, sb) = streams(&mut h, a2.key, b2.key);
    echo(&mut h, sa, sb, b"back");
    let link = &h.peers[B].node.link;
    let peer = link.peer_of(&h.peers[A].id).expect("a link peer");
    assert!(link.status(peer).expect("status").healthy());
}
