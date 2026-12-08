//! Harness tests of QUIC over link peers only: no connection without a session, endpoint
//! answers through the link, pokes, restarts and rekeys (15-link.md, rules 15–19;
//! 16-link-handshake.md, invariants 12, 13, 16).

use super::harness::Harness;
use super::tests::{A, B, LIMIT, connect, read, streams, write};
use super::tests_relay::{quic_in_send, relay_connected};
use super::{Cmd, ConnKey, Input};
use crate::msg::Value;
use bytes::BytesMut;
use lattice_link::harness::frames;
use lattice_transport::TransportError;
use std::time::Duration;

/// The link's `TICK`: a held peer is pinged once per tick (13-path-control.md, rule 7).
const TICK: Duration = Duration::from_secs(1);
/// One round trip through the harness relay: 4 hops of 10 ms.
const RELAY_RTT: Duration = Duration::from_millis(40);
const INIT: u8 = 0x33;

/// Whether `bytes` is a QUIC Initial: a long header of packet type 0 (RFC 9000, 17.2.2).
fn is_initial(bytes: &[u8]) -> bool {
    bytes.first().is_some_and(|b| b & 0xf0 == 0xc0)
}

/// The end side `i` published for `conn`, if any.
fn ended(h: &Harness, i: usize, conn: ConnKey) -> Option<TransportError> {
    h.peers[i].shown.get(&conn).and_then(|s| s.ended.clone())
}

/// Steps until side `i`'s connection `key` ended, at most `limit`: its end.
fn until_ended(h: &mut Harness, i: usize, key: ConnKey, limit: Duration) -> TransportError {
    let end = h.now + limit;
    while h.now < end {
        if let Some(e) = ended(h, i, key) {
            return e;
        }
        h.run_for(Duration::from_millis(5));
    }
    panic!("side {i}: no end within {limit:?}");
}

/// Rules 15–16: a QUIC Initial from an address with no link session reaches no endpoint, so
/// it opens no connection and gets no answer.
#[test]
fn an_unauthenticated_initial_opens_no_connection() {
    // A real Initial for B, from a run where A reached B first.
    let mut other = Harness::new();
    other.restart(A);
    let mark = other.sent[A].len();
    connect(&mut other, A, B);
    let initial = other.sent[A][mark..]
        .iter()
        .find(|(_, b)| is_initial(b))
        .map(|(_, b)| b.clone())
        .expect("an Initial");
    // B never had a link session with A here.
    let mut h = Harness::new();
    let accept = h.cmd(B, Cmd::Accept);
    let from = h.peers[A].addr;
    h.input(
        B,
        Input::Datagram {
            from,
            bytes: BytesMut::from(&initial[..]),
        },
    );
    h.run_for(Duration::from_secs(1));
    assert!(h.peers[B].node.conns.is_empty(), "no connection");
    assert!(h.sent[B].is_empty(), "no answer");
    assert_eq!(h.take(B, accept), None);
}

/// Rules 17, 51: a relay peer's QUIC packet after a restart meets no connection; the
/// stateless reset goes back to it through the relay and ends its old connection.
#[test]
fn a_stateless_reset_reaches_a_relay_peer() {
    let mut h = Harness::relay_only();
    let (a, b) = relay_connected(&mut h);
    let (sa, _) = streams(&mut h, a.key, b.key);
    let mark = h.sent[B].len();
    h.restart(B);
    let start = h.now;
    assert_eq!(read(&mut h, A, sa, 1), Err(TransportError::Closed));
    // The restarted side's register, then the surviving side's next ping (rule 51).
    let bound = 2 * RELAY_RTT + TICK + 3 * RELAY_RTT;
    assert!(h.now - start <= bound, "reset after {:?}", h.now - start);
    let to_a = h.public_ip(A);
    let raw = h.sent[B][mark..]
        .iter()
        .filter(|(to, _)| to.ip() == to_a)
        .count();
    assert_eq!(raw, 0, "nothing raw to A");
    let quic = h.sent[B][mark..]
        .iter()
        .filter(|(_, b)| quic_in_send(b).is_some())
        .count();
    assert!(quic > 0, "the reset went in a SEND");
}

/// Invariant 12 (rule 27): a completed handshake pokes the peer's connections on both
/// sides. Here the rekey at `REKEY_AFTER` (rule 24): each side's QUIC sends a PING at once.
#[test]
fn a_new_session_pokes_both_sides() {
    let mut h = Harness::new();
    let (a, b) = connect(&mut h, A, B);
    h.run_for(Duration::from_secs(110));
    let mark = h.sent[A].len();
    // Step to the rekey's `INIT`.
    while !h.sent[A][mark..]
        .iter()
        .any(|(_, b)| b.first() == Some(&INIT))
    {
        assert!(h.step(), "no rekey");
        assert!(h.now < Duration::from_secs(140), "no rekey by {:?}", h.now);
    }
    let before = [pings(&h, A, a.key), pings(&h, B, b.key)];
    // `RESP`, then the `CONFIRM`: one round trip and a hop.
    h.run_for(Duration::from_millis(35));
    let after = [pings(&h, A, a.key), pings(&h, B, b.key)];
    assert!(after[0] > before[0], "A poked: {before:?} → {after:?}");
    assert!(after[1] > before[1], "B poked: {before:?} → {after:?}");
}

/// The PING frames side `i` sent on `key` so far (quinn-proto's frame counters).
fn pings(h: &Harness, i: usize, key: ConnKey) -> u64 {
    let c = h.peers[i].node.conns.get(&key).expect("live");
    c.quinn.as_ref().map_or(0, |(_, q)| q.stats().frame_tx.ping)
}

/// Invariant 13 (rules 23, 51): the worker restarts; both decks' old connections end
/// within `TICK` plus 3 RTTs after its `REG_OK`.
#[test]
fn a_restarted_acceptor_resets_two_decks() {
    let mut h = Harness::with_relay(0);
    let c = h.add(3);
    h.run_for(Duration::from_millis(100));
    let (a, _) = connect(&mut h, A, B);
    let (c_conn, _) = connect(&mut h, c, B);
    h.run_for(Duration::from_secs(2));
    h.restart(B);
    let start = h.now;
    let bound = 2 * RELAY_RTT + TICK + 3 * RELAY_RTT;
    assert_eq!(until_ended(&mut h, A, a.key, LIMIT), TransportError::Closed);
    assert_eq!(
        until_ended(&mut h, c, c_conn.key, LIMIT),
        TransportError::Closed
    );
    assert!(
        h.now - start <= bound,
        "both reset after {:?}",
        h.now - start
    );
}

/// Invariant 13 (rules 23, 51): the deck that dialed restarts; the worker's old connection
/// ends within `TICK` plus 3 RTTs after the deck's `REG_OK`.
#[test]
fn a_restarted_dialer_resets_the_old_connection() {
    let mut h = Harness::with_relay(0);
    let (_, b) = relay_connected(&mut h);
    h.run_for(Duration::from_secs(2));
    h.restart(A);
    let start = h.now;
    assert_eq!(until_ended(&mut h, B, b.key, LIMIT), TransportError::Closed);
    let bound = 2 * RELAY_RTT + TICK + 3 * RELAY_RTT;
    assert!(h.now - start <= bound, "reset after {:?}", h.now - start);
}

/// Invariant 16 (rules 24–25; S13): the deck's network drops 20 s before the rekey moment
/// and returns 80 s after it, past `REJECT_AFTER`. The held peer's old keys stay live, so
/// the same connection carries what the deck typed meanwhile.
#[test]
fn an_outage_across_the_rekey_keeps_the_session() {
    let mut h = Harness::new();
    let (a, b) = connect(&mut h, A, B);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.run_for(Duration::from_secs(100) - h.now);
    h.drop_from = Some(A);
    h.drop_to = Some(A);
    assert_eq!(write(&mut h, A, sa, b"typed"), Some(Value::Done(Ok(()))));
    h.run_for(Duration::from_secs(100));
    let inits = h.sent[A]
        .iter()
        .filter(|(_, b)| frames::inner(b).first() == Some(&INIT))
        .count();
    assert!(inits > 0, "the rekey was tried during the outage");
    h.drop_from = None;
    h.drop_to = None;
    h.input(A, Input::NetworkChanged);
    let start = h.now;
    assert_eq!(read(&mut h, B, sb, 5), Ok(b"typed".to_vec()));
    assert!(
        h.now - start <= Duration::from_secs(2),
        "{:?}",
        h.now - start
    );
    assert_eq!(ended(&h, A, a.key), None, "the same connection");
    assert_eq!(ended(&h, B, b.key), None);
}

/// Rule 16: TLS must prove the key the link session ran with. A dialer whose TLS key is
/// another node's sees its connection end with `transport.identity_mismatch` once the
/// acceptor checked its certificate, and the acceptor yields nothing.
#[test]
fn a_tls_key_other_than_the_link_peer_closes() {
    let mut h = Harness::new();
    h.swap_tls(A, 9);
    h.reach(A, B).expect("the link session holds");
    let accept = h.cmd(B, Cmd::Accept);
    let peer = h.peers[B].id;
    let dial = h.cmd(A, Cmd::Connect { peer });
    let a = match h.wait(A, dial, LIMIT) {
        Some(Value::Conn(Ok(a))) => a.key,
        Some(Value::Conn(Err(e))) => return assert_eq!(e, TransportError::IdentityMismatch),
        other => panic!("no dial reply: {other:?}"),
    };
    let end = until_ended(&mut h, A, a, LIMIT);
    assert_eq!(end, TransportError::IdentityMismatch);
    h.run_for(Duration::from_secs(1));
    assert_eq!(h.take(B, accept), None, "nothing accepted");
}
