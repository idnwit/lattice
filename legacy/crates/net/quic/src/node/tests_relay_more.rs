//! More harness tests through an in-process `MemRelay`: relay restart (S8), replay, inbound
//! tracking, status order (12-node.md, rules 10, 19; 01-transport.md, Paths rule 10).

use super::harness::Harness;
use super::tests::{A, B, read, streams, write};
use super::tests_relay::{healthy, quic_in_send, relay_connected};
use super::{CallId, Cmd, ConnKey, Input};
use crate::msg::{NewConn, NewStream, Value};
use lattice_link::LinkCall;
use lattice_link::harness::MemRelay;
use std::time::Duration;

/// S8 end to end: the relay restarts and forgets every token. Missed peer pings kill both
/// relay paths and re-register both nodes, and the same connection carries the input.
#[test]
fn a_relay_restart_recovers_on_the_same_connection() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    MemRelay::restart(&mut h.relays[0]);
    assert_eq!(write(&mut h, A, sa, b"typed"), Some(Value::Done(Ok(()))));
    let start = h.now;
    let got = h.wait_read(B, sb, Duration::from_secs(15));
    assert_eq!(got, Some(Ok(Some(b"typed".to_vec().into()))));
    assert!(
        h.now - start <= Duration::from_millis(3200),
        "S8: 2.2–3.2 s by tick phase, took {:?}",
        h.now - start
    );
}

/// 01-transport.md, Paths rule 10; D3: a captured relay packet replayed raw from another
/// address reaches no connection, so it never moves one off its virtual address.
#[test]
fn a_raw_replay_from_another_address_never_moves_a_relay_connection() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    let remote = |h: &Harness| {
        let c = h.peers[B].node.conns.get(&b.key).expect("live");
        c.quinn.as_ref().map(|(_, q)| q.remote_address())
    };
    let before = remote(&h);
    // The attacker holds A's next packet back and sends its QUIC bytes raw first.
    h.drop_from = Some(A);
    let mark = h.sent[A].len();
    let w = h.cmd(
        A,
        Cmd::Write {
            conn: a.key,
            stream: sa.id,
            bytes: b"x".to_vec().into(),
        },
    );
    h.drop_from = None;
    let quic = h.sent[A][mark..]
        .iter()
        .find_map(|(_, b)| quic_in_send(b).map(<[u8]>::to_vec))
        .expect("a SEND");
    let quic = quic.as_slice();
    let attacker: std::net::SocketAddr = "10.0.0.66:6666".parse().expect("addr");
    h.input(
        B,
        Input::Datagram {
            from: attacker,
            bytes: quic.into(),
        },
    );
    assert_eq!(remote(&h), before, "still the virtual address");
    let to_attacker = h.sent[B].iter().filter(|(to, _)| *to == attacker).count();
    assert_eq!(to_attacker, 0, "nothing goes to the replay's source");
    h.run_for(Duration::from_millis(500));
    assert_eq!(remote(&h), before);
    h.take(A, w);
    assert_eq!(write(&mut h, B, sb, b"ok"), Some(Value::Done(Ok(()))));
    assert_eq!(
        read(&mut h, A, sa, 2),
        Ok(b"ok".to_vec()),
        "the connection still works"
    );
}

/// The accepting side holds its link peer once the inbound connection is up, so it pings
/// it and sees its stalls too (16-link-handshake.md, rule 36).
#[test]
fn an_accepted_relay_connection_is_tracked() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    streams(&mut h, a.key, b.key);
    h.run_for(Duration::from_secs(3));
    let link = &h.peers[B].node.link;
    let peer = link.peer_of(&h.peers[A].id).expect("a link peer");
    let rtt = link.status(peer).map(|s| s.path().rtt());
    assert!(rtt.is_some_and(|r| r > Duration::ZERO), "pinged: {rtt:?}");
    assert!(healthy(&h, B));
}

/// 12-node.md, rule 19: `LinkHandle::set_home` returns after the statuses show the new
/// home relay: `Node` publishes them before its reply.
#[test]
fn a_home_change_publishes_the_statuses_before_its_reply() {
    let mut h = Harness::with_relay(1);
    h.run_for(Duration::from_millis(100));
    let mark = h.trace.len();
    let relay = h.relays[1].home();
    h.cmd(A, Cmd::Link(LinkCall::SetHome(Some(relay))));
    let outs: Vec<&str> = h.trace[mark..]
        .iter()
        .filter(|(_, side, _)| *side == A)
        .map(|(_, _, out)| out.as_str())
        .collect();
    let relays = outs.iter().position(|o| o.starts_with("Relays"));
    let reply = outs.iter().position(|o| o.starts_with("Reply"));
    assert!(relays.is_some() && relays < reply, "outputs: {outs:?}");
    assert!(
        outs[relays.unwrap_or(0)].contains("10.0.9.1"),
        "the new home first"
    );
}

/// The PING and ACK frames side `i` sent on `key` so far (quinn-proto's frame counters).
fn pings_acks(h: &Harness, i: usize, key: ConnKey) -> (u64, u64) {
    let c = h.peers[i].node.conns.get(&key).expect("live");
    let q = c.quinn.as_ref().map(|(_, q)| q.stats().frame_tx);
    q.map_or((0, 0), |f| (f.ping, f.acks))
}

/// Starts a write of `n` bytes on side `i`.
fn start_write(h: &mut Harness, i: usize, s: NewStream, n: usize) -> CallId {
    let (conn, stream, bytes) = (s.conn, s.id, vec![5u8; n].into());
    h.cmd(
        i,
        Cmd::Write {
            conn,
            stream,
            bytes,
        },
    )
}

/// Waits for the first pushed read of `s` on side `i`: its bytes and the time since
/// `start`.
fn read_done(h: &mut Harness, i: usize, s: NewStream, start: Duration) -> (usize, Duration) {
    match h.wait_read(i, s, Duration::from_secs(60)) {
        Some(Ok(Some(b))) => (b.len(), h.now - start),
        other => panic!("side {i} at {:?}: {other:?}", h.now - start),
    }
}

/// D61, 12-node.md › Busy peer: both sides stream at their congestion window when the
/// deck's network drops for 20 s. Each side fires its PTO when its first `PONG` shows
/// the other back (the warp), so both windows free within a few relay RTTs of each other.
/// PTO probes and pokes are the only PINGs: they never outnumber ACKs, and stop with the
/// traffic.
///
/// RED without the warp: both recover only on their PTOs, 11.9 s and 12.0 s after the
/// outage.
#[test]
fn two_busy_senders_recover_together() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.drop_from = Some(A);
    h.drop_to = Some(A);
    let wb = start_write(&mut h, B, sb, BULK);
    let wa = start_write(&mut h, A, sa, BULK);
    h.run_for(Duration::from_secs(20));
    h.drop_from = None;
    h.drop_to = None;
    let before = [pings_acks(&h, A, a.key), pings_acks(&h, B, b.key)];
    h.input(A, Input::NetworkChanged);
    let start = h.now;
    let (got_a, ta) = read_done(&mut h, A, sa, start);
    let (got_b, tb) = read_done(&mut h, B, sb, start);
    // 1.16 s here: each side heals at its next tick (≤ 1 s), then a few relay RTTs.
    assert!(
        ta.max(tb) <= Duration::from_secs(2),
        "TTR A {ta:?}, B {tb:?}"
    );
    let gap = ta.abs_diff(tb);
    assert!(gap <= Duration::from_millis(200), "A {ta:?}, B {tb:?}");
    let rest = BULK - got_a;
    assert_eq!(read(&mut h, A, sa, rest).map(|v| v.len()), Ok(rest));
    let rest = BULK - got_b;
    assert_eq!(read(&mut h, B, sb, rest).map(|v| v.len()), Ok(rest));
    assert_eq!(h.take(A, wa), Some(Value::Done(Ok(()))));
    assert_eq!(h.take(B, wb), Some(Value::Done(Ok(()))));
    let done = [pings_acks(&h, A, a.key), pings_acks(&h, B, b.key)];
    for i in [A, B] {
        let (pings, acks) = (done[i].0 - before[i].0, done[i].1 - before[i].1);
        assert!(pings <= acks, "side {i}: {pings} PINGs, {acks} ACKs");
    }
    // Quiet: only keep-alives (one per 5 s), no PING exchange left over.
    h.run_for(Duration::from_secs(10));
    for (i, key) in [(A, a.key), (B, b.key)] {
        let pings = pings_acks(&h, i, key).0 - done[i].0;
        assert!(pings <= 2, "side {i}: {pings} PINGs in 10 s of quiet");
    }
}

/// The deck streams at its window when its own network drops for `outage`; returns its
/// connections and its stream to the worker.
fn busy_deck_outage(h: &mut Harness, outage: Duration) -> (NewConn, NewStream, CallId) {
    let (a, b) = relay_connected(h);
    let (sa, sb) = streams(h, a.key, b.key);
    h.drop_from = Some(A);
    h.drop_to = Some(A);
    let wa = start_write(h, A, sa, BULK);
    h.run_for(outage);
    h.drop_from = None;
    h.drop_to = None;
    h.input(A, Input::NetworkChanged);
    (a, sb, wa)
}

const BULK: usize = 400_000;

/// Busy peer: after a 40 s outage the busy deck's next PTO is about 37 s away; the warp
/// still reaches it, so the worker reads everything on the same connection within 2 s.
#[test]
fn a_busy_sender_recovers_after_a_40_s_outage() {
    let mut h = Harness::with_relay(0);
    let (_, sb, wa) = busy_deck_outage(&mut h, Duration::from_secs(40));
    let start = h.now;
    let (got, ttr) = read_done(&mut h, B, sb, start);
    assert!(ttr <= Duration::from_secs(2), "TTR {ttr:?}");
    assert_eq!(
        read(&mut h, B, sb, BULK - got).map(|v| v.len()),
        Ok(BULK - got)
    );
    assert_eq!(h.take(A, wa), Some(Value::Done(Ok(()))));
}

/// FR5: after 100 s without a packet the idle timer is the busy deck's next timer, and the
/// warp must not fire it: the connection is still open 1 s after the deck came back.
#[test]
fn a_warp_never_fires_the_idle_timer() {
    let mut h = Harness::with_relay(0);
    let (a, _, _) = busy_deck_outage(&mut h, Duration::from_secs(100));
    h.run_for(Duration::from_secs(1));
    let lost = h.peers[A].node.conns.get(&a.key).map(|c| c.lost.clone());
    assert_eq!(lost, Some(None));
}
