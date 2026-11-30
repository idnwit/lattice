//! Peer ping event sequences (13-path-control.md › Test plan; 10-netcore.md, invariants
//! 7–9; rules 5–7a, 10, 11, 18). A second relay path stands in for the M2.5 direct one.

use super::tests::*;
use super::*;
use lattice_relay_proto::{PeerMsg, RelayMsg, decode};

/// The worker through `R` (current) and `X`, both registered; ticks at k·1000.
pub(super) fn two_paths() -> Sim {
    let mut s = Sim::new();
    s.core.acquire(x(), id(101)).unwrap();
    for (to, n, _) in registers(&s.tick(-2000)) {
        s.from(-2000, to, &reg_ok(n, 4000, 1));
    }
    s.core.route(t(0), worker(), r());
    s.core.add_path(worker(), x());
    s
}

/// One round at `ms`: a tick, then each `PEER_PING` answered after `rtt(via)` ms, in time
/// order; `None` loses it. Returns every action.
pub(super) fn round(s: &mut Sim, ms: i64, rtt: impl Fn(SocketAddr) -> Option<i64>) -> Vec<Action> {
    let mut acts = s.tick(ms);
    let mut answers: Vec<(i64, SocketAddr, u64)> = pings(&acts)
        .into_iter()
        .filter_map(|(via, t)| Some((ms + rtt(via)?, via, t)))
        .collect();
    answers.sort();
    for (at, via, t) in answers {
        acts.extend(s.from(at, via, &recv_peer(PeerMsg::Pong(t))).actions);
    }
    acts
}

/// `R` answers after `r_ms`, `X` after `x_ms`.
pub(super) fn rtts(r_ms: Option<i64>, x_ms: Option<i64>) -> impl Fn(SocketAddr) -> Option<i64> {
    move |via| if via == r() { r_ms } else { x_ms }
}

/// Whether any `Status` moved the worker to `X`.
fn switched_to_x(acts: &[Action]) -> bool {
    routes(acts).iter().any(|(via, poke)| *via == x() && *poke)
}

#[test]
fn one_lost_ping_never_fails_over() {
    let mut s = two_paths();
    round(&mut s, 0, rtts(Some(30), Some(80)));
    let mut acts = round(&mut s, 1000, rtts(None, Some(80)));
    acts.extend(round(&mut s, 2000, rtts(Some(30), Some(80))));
    acts.extend(round(&mut s, 3000, rtts(Some(30), Some(80))));
    assert!(routes(&acts).is_empty(), "no switch, no stall: {acts:?}");
    assert_eq!(s.core.peers[&worker()].current, 0);
}

#[test]
fn two_missed_pings_mark_the_path_dead_within_3_s() {
    let mut s = two_paths();
    round(&mut s, 0, rtts(Some(30), Some(80)));
    // R fails at 31, right after its PEER_PONG: the worst tick phase.
    assert!(!switched_to_x(&round(&mut s, 1000, rtts(None, Some(80)))));
    assert!(!switched_to_x(&round(&mut s, 2000, rtts(None, Some(80)))));
    let acts = s.tick(3000);
    assert!(
        switched_to_x(&acts),
        "dead at 3000 − 31 ≤ 3 s; failover in that step"
    );
    assert_eq!(
        registers(&acts)[0].0,
        r(),
        "its registration's suspect round"
    );
    assert!(
        health(&acts).iter().all(|h| h.0),
        "X is alive: never stalled"
    );
}

#[test]
fn jitter_around_the_margin_never_switches() {
    let mut s = two_paths();
    let mut acts = Vec::new();
    for k in 0..20 {
        // R's RTT is 100 ms, so X must beat 80 ms: its samples alternate 75 and 85.
        let x_ms = if k % 2 == 0 { 75 } else { 85 };
        acts.extend(round(&mut s, k * 1000, rtts(Some(100), Some(x_ms))));
    }
    assert!(!switched_to_x(&acts));
    assert_eq!(s.core.peers[&worker()].current, 0);
}

#[test]
fn one_low_outlier_never_switches() {
    let mut s = two_paths();
    let mut acts = Vec::new();
    for k in 0..10 {
        let x_ms = if k == 3 { 20 } else { 120 };
        acts.extend(round(&mut s, k * 1000, rtts(Some(100), Some(x_ms))));
    }
    assert!(!switched_to_x(&acts));
    assert_eq!(s.core.peers[&worker()].current, 0);
}

#[test]
fn better_for_2_rounds_switches() {
    let mut s = two_paths();
    round(&mut s, 0, rtts(Some(100), Some(20)));
    let acts = round(&mut s, 1000, rtts(Some(100), Some(20)));
    assert!(!switched_to_x(&acts), "not on round 1");
    assert_eq!(s.core.peers[&worker()].paths[1].better, 1);
    let acts = s.tick(2000);
    assert!(switched_to_x(&acts), "on round 2");
    let p = &s.core.peers[&worker()];
    assert!(p.paths.iter().all(|x| x.better == 0), "counters reset");
    let back = round(&mut s, 3000, rtts(Some(100), Some(20)));
    assert!(routes(&back).iter().all(|(via, _)| *via == x()), "{back:?}");
}

/// FR1: a send error is a lost packet. A storm that loses one tick's `PEER_PING` is one
/// miss, never a stall.
#[test]
fn a_send_error_storm_shorter_than_2_ticks_never_stalls() {
    let mut s = Sim::up(-3500, 0);
    let mut acts = Vec::new();
    for ms in (400..=1400).step_by(100) {
        if ms == 500 {
            acts.extend(s.tick(500));
        }
        acts.extend(s.failed(ms, r()));
    }
    for ms in [1500, 2500, 3500] {
        let tick = s.tick(ms);
        acts.extend(s.answer(ms, &tick));
        acts.extend(tick);
    }
    assert!(health(&acts).iter().all(|h| h.0), "{acts:?}");
    assert_eq!(s.core.peer_healthy(worker()), Some(true));
}

#[test]
fn a_network_change_pings_now_and_shows_no_false_stall() {
    let mut s = two_paths();
    round(&mut s, 0, rtts(Some(30), Some(80)));
    let acts = s.changed(500);
    let mut to: Vec<SocketAddr> = pings(&acts).iter().map(|p| p.0).collect();
    to.sort();
    assert_eq!(to, [r(), x()], "every path, same step");
    assert!(statuses(&acts).is_empty(), "no path marked dead");
    let mut later = Vec::new();
    for k in 1..5 {
        later.extend(round(&mut s, k * 1000, rtts(Some(30), Some(80))));
    }
    assert!(health(&later).iter().all(|h| h.0), "{later:?}");
}

#[test]
fn reg_ok_pings_at_once() {
    let mut s = Sim::up(-3500, 0);
    let n = Sim::last_nonce(&s.changed(0));
    let acts = s.from(60, r(), &reg_ok(n, 4000, 2)).actions;
    assert_eq!(pings(&acts).iter().map(|p| p.0).collect::<Vec<_>>(), [r()]);
    assert_eq!(health(&acts), [(true, true)]);
}

/// Invariant 7, Path rule 5: only the last `PEER_PING`'s `PEER_PONG` heals, with a poke.
#[test]
fn a_pong_heals_a_stalled_peer() {
    let mut s = Sim::up(-3500, 0);
    let old = pings(&s.tick(500))[0].1;
    s.tick(1500);
    let acts = s.tick(2500);
    assert_eq!(health(&acts), [(false, false)]);
    let last = pings(&acts)[0].1;
    let stale = s.from(2510, r(), &recv_peer(PeerMsg::Pong(old))).actions;
    assert!(stale.is_empty(), "an older PEER_PING's PEER_PONG");
    let acts = s.from(2560, r(), &recv_peer(PeerMsg::Pong(last))).actions;
    assert_eq!(health(&acts), [(true, true)]);
    assert_eq!(statuses(&acts)[0].rtt, Duration::from_millis(60));
}

/// Invariant 8, rule 11: one suspect round, on the tick the relay path dies.
#[test]
fn a_dead_relay_path_reregisters_at_once() {
    let mut s = Sim::up(-3500, 0);
    assert!(registers(&s.tick(500)).is_empty());
    assert!(registers(&s.tick(1500)).is_empty());
    assert_eq!(registers(&s.tick(2500)).len(), 1);
    assert!(s.core.relays.home().unwrap().round.is_some());
    assert_eq!(
        registers(&s.tick(3000)).len(),
        0,
        "the round's own timer, not again"
    );
}

/// Invariant 9, rule 6: a relay `PONG` only updates the relay RTT or rebinds.
#[test]
fn a_relay_pong_never_pokes() {
    let mut s = Sim::up(-3500, 0);
    for k in 0..3 {
        s.tick(500 + k * 1000);
    }
    assert!(
        s.from(2600, r(), &pong(4000)).actions.is_empty(),
        "same address"
    );
    let acts = s.from(2700, r(), &pong(4001)).actions;
    assert!(statuses(&acts).is_empty(), "a new address rebinds, no poke");
}

/// Path rules 3 and 4: a `PEER_PING` from any peer gets an equal-sized `PEER_PONG` on the
/// same path.
#[test]
fn a_peer_ping_gets_its_pong_on_the_same_path() {
    let mut s = Sim::new();
    s.registered(-1000);
    let ping = wire(&RelayMsg::Recv {
        src: id(7),
        packet: &PeerMsg::Ping(42).encode(),
    });
    let step = s.from(0, r(), &ping);
    assert!(step.packet.is_none(), "never a QUIC packet");
    let [Action::Send { to, bytes }] = step.actions.as_slice() else {
        panic!("want one send, got {:?}", step.actions)
    };
    assert_eq!(*to, r());
    let Ok(RelayMsg::Send { dst, packet, .. }) = decode(bytes) else {
        panic!("want a SEND")
    };
    assert_eq!(
        (dst, PeerMsg::decode(packet)),
        (id(7), Some(PeerMsg::Pong(42)))
    );
}

/// Rule 7: a QUIC `RECV` through another relay moves the route and says so, without a
/// poke; it changes no health.
#[test]
fn a_recv_through_another_relay_moves_the_route() {
    let mut s = Sim::linked(-1000);
    s.core.acquire(x(), id(101)).unwrap();
    let n = registers(&s.tick(-900))[0].1;
    s.from(-900, x(), &reg_ok(n, 4000, 2));
    let acts = s.from(0, x(), &recv(worker())).actions;
    let st = statuses(&acts);
    assert_eq!(st.len(), 1);
    assert_eq!((st[0].via, st[0].healthy, st[0].poke), (x(), true, false));
}

/// A `RECV` from a peer no dial or connection routed tracks nothing: no ping, no status,
/// no deadline, however many sources there are.
#[test]
fn a_recv_from_an_unknown_peer_tracks_nothing() {
    let mut s = Sim::new();
    s.registered(-5000);
    for seed in 10..40 {
        let step = s.from(0, r(), &recv(id(seed)));
        assert!(step.packet.is_some(), "the packet still reaches quinn");
        assert!(step.actions.is_empty());
    }
    assert!(s.core.peers.is_empty());
    let log = s.run(30_000, Net::Down);
    assert!(log.iter().all(|(_, a)| matches!(a, Action::Send { .. })));
    assert!(pings(&log.into_iter().map(|(_, a)| a).collect::<Vec<_>>()).is_empty());
}

/// Path rule 13, FR7: a `PEER_PING` sent 10 ms before a tick is not yet missed, so a
/// network change after one miss never stalls.
#[test]
fn a_ping_just_before_a_tick_is_not_yet_missed() {
    let mut s = Sim::up(-3500, 0);
    let mut all = s.tick(500);
    all.extend(s.tick(1500));
    assert_eq!(s.core.peers[&worker()].paths[0].missed, 1);
    let changed = s.changed(2490);
    all.extend(s.tick(2500));
    all.extend(s.answer(2490, &changed));
    let tick = s.tick(3500);
    all.extend(s.answer(3500, &tick));
    all.extend(tick);
    assert!(health(&all).iter().all(|h| h.0), "{all:?}");
}

/// Rule 7: a QUIC `RECV` through another relay moves the route but keeps the pending
/// `PEER_PING`, so alternating relays never forgive a miss.
#[test]
fn a_reroute_keeps_the_pending_miss() {
    let mut s = Sim::linked(-1000);
    s.core.acquire(x(), id(101)).unwrap();
    let n = registers(&s.tick(-900))[0].1;
    s.from(-900, x(), &reg_ok(n, 4000, 2));
    s.tick(0);
    s.from(100, x(), &recv(worker()));
    s.tick(1000);
    s.from(1100, r(), &recv(worker()));
    assert_eq!(health(&s.tick(2000)), [(false, false)], "missed 2");
}
