//! Peer ping event sequences (13-path-control.md › Test plan, Invariants 1 and 2;
//! 10-netcore.md, invariants 7–9; rules 5–7a, 10, 11, 18). One path per peer until M2.5.

use super::path::MISSED_DEAD;
use super::tests::*;
use super::*;
use lattice_relay_proto::{PeerMsg, RelayMsg, decode};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

/// One round at `ms`: a tick, then its `PEER_PING` answered after `rtt` ms (`None`: lost).
fn round(s: &mut Sim, ms: i64, rtt: Option<i64>) -> Vec<Action> {
    let mut acts = s.tick(ms);
    if let (Some(rtt), Some((via, t))) = (rtt, pings(&acts).first().copied()) {
        acts.extend(s.from(ms + rtt, via, &recv_peer(PeerMsg::Pong(t))).actions);
    }
    acts
}

/// The worker through `R`, ticking at k·1000 from 0.
fn one_path() -> Sim {
    let mut s = Sim::new();
    s.registered(-2000);
    s.core.route(t(0), worker(), r());
    s
}

/// Path rule 7: one lost `PEER_PONG` is one miss, never a stall.
#[test]
fn one_lost_ping_never_stalls() {
    let mut s = one_path();
    round(&mut s, 0, Some(30));
    let mut acts = round(&mut s, 1000, None);
    acts.extend(round(&mut s, 2000, Some(30)));
    acts.extend(round(&mut s, 3000, Some(30)));
    assert!(health(&acts).iter().all(|h| h.0), "{acts:?}");
}

/// 13-path-control.md, invariant 2: the path fails right after its `PEER_PONG`, the worst
/// tick phase, and is dead within 3 s; its registration re-registers in that step.
#[test]
fn two_missed_pings_mark_the_path_dead_within_3_s() {
    let mut s = one_path();
    round(&mut s, 0, Some(30));
    assert!(
        health(&round(&mut s, 1000, None)).is_empty(),
        "the last one answered"
    );
    assert!(health(&round(&mut s, 2000, None)).is_empty(), "missed 1");
    let acts = s.tick(3000);
    assert_eq!(health(&acts), [(false, false)], "dead at 3000 − 30 ≤ 3 s");
    assert_eq!(registers(&acts)[0].0, r(), "its registration is suspect");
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
    let mut s = one_path();
    s.core.route(t(0), id(5), r());
    round(&mut s, 0, Some(30));
    let acts = s.changed(500);
    let to: Vec<SocketAddr> = pings(&acts).iter().map(|p| p.0).collect();
    assert_eq!(to, [r(), r()], "every peer, same step");
    assert!(statuses(&acts).is_empty(), "no path marked dead");
    let mut later = Vec::new();
    for k in 1..5 {
        later.extend(round(&mut s, k * 1000, Some(30)));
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
    assert!(s.core.relays.home().unwrap().client.retrying());
    assert_eq!(
        registers(&s.tick(3000)).len(),
        0,
        "the client's own timer, not again"
    );
}

/// Invariant 9, rule 6: a relay `PONG` never pokes; a new address only re-registers.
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
    assert_eq!(s.core.peers[&worker()].path.missed, 1);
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

/// The test's own record of the path: its answered samples and its misses.
#[derive(Debug, Default)]
struct Seen {
    samples: Vec<Duration>,
    lost: u8,
    pending: bool,
}

impl Seen {
    fn rtt(&self) -> Option<Duration> {
        self.samples.iter().rev().take(3).min().copied()
    }

    fn alive(&self) -> bool {
        self.rtt().is_some() && self.lost < MISSED_DEAD
    }
}

proptest! {
    #![proptest_config(Config {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x9a7e_0016),
        ..Config::default()
    })]

    /// 13-path-control.md, invariant 1: while the path is alive, the RTT shown is the min
    /// of its last 3 samples; a dead path shows none, and the peer is stalled exactly then.
    #[test]
    fn latency_is_known_while_a_path_is_alive(rounds in proptest::collection::vec(proptest::option::weighted(0.75, 1u16..400), 1..40)) {
        let mut s = one_path();
        let (mut seen, mut shown) = (Seen::default(), Duration::ZERO);
        for (k, got) in (0i64..).zip(rounds) {
            if seen.pending {
                seen.lost = seen.lost.saturating_add(1);
            }
            seen.pending = true;
            let acts = round(&mut s, k * 1000, got.map(i64::from));
            if let Some(v) = got {
                seen.samples.push(Duration::from_millis(v.into()));
                (seen.lost, seen.pending) = (0, false);
            }
            if let Some(st) = statuses(&acts).last() {
                shown = st.rtt;
            }
            let (healthy, rtt) = s.core.link(worker());
            let want = if seen.alive() { seen.rtt() } else { None };
            prop_assert_eq!(rtt, want.unwrap_or_default(), "round {}", k);
            prop_assert!(shown.abs_diff(rtt) < Duration::from_millis(1), "shown {:?}, rtt {:?}", shown, rtt);
            prop_assert_eq!(healthy, seen.lost < MISSED_DEAD);
        }
    }
}
