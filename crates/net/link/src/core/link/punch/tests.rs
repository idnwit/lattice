//! Candidates, acks, punch rounds and the selector over relay and direct paths, on
//! `harness::Pipe` with simulated NATs (13-path-control.md, rules 21, 26–36;
//! 16-link-handshake.md, rules 37, 38; invariants 2, 7, 8, 11; 16-link-handshake.md,
//! invariant 15).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::super::TICK;
use super::super::peers::MAX_DIRECT_PATHS;
use super::super::ping::PathPing;
use super::super::tests::{DATA, INIT, Pipe, inner, peer, reach_at};
use super::*;
use crate::harness::{Fate, Flight, Mapping};
use lattice_transport::PathKind;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

const SEC: Duration = Duration::from_secs(1);

/// Two nodes behind NATs with `ma` and `mb`, at home on one relay, with a session through
/// it. `held` makes each hold the other, as a QUIC connection would.
fn pair(ma: Mapping, mb: Mapping, held: bool) -> (Pipe, usize, usize) {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let b = p.add_node_behind(2, Some(r), mb);
    let a = p.add_node_behind(1, Some(r), ma);
    p.run_for(SEC);
    let (relay, _) = p.relay(r).unwrap();
    reach_at(&mut p, a, b, relay, None).unwrap();
    p.run_for(Duration::from_millis(100));
    if held {
        hold(&mut p, a, b);
        hold(&mut p, b, a);
    }
    (p, a, b)
}

fn hold(p: &mut Pipe, i: usize, j: usize) {
    let pj = peer(p, i, j).unwrap();
    let now = p.now();
    p.core(i).unwrap().hold(now, pj);
}

fn release(p: &mut Pipe, i: usize, j: usize) {
    let pj = peer(p, i, j).unwrap();
    let now = p.now();
    p.core(i).unwrap().release(now, pj);
}

fn node(p: &Pipe, i: usize) -> NodeId {
    p.id(i).unwrap()
}

/// The kind of path node `i` sends on to node `j`.
fn kind(p: &mut Pipe, i: usize, j: usize) -> PathKind {
    let pj = peer(p, i, j).unwrap();
    p.core(i).unwrap().status(pj).unwrap().path().kind()
}

/// Node `i`'s paths to node `j`.
fn paths(p: &mut Pipe, i: usize, j: usize) -> Vec<Path> {
    let id = node(p, j);
    p.core(i).unwrap().peers.get(&id).unwrap().paths.clone()
}

fn punch_of(p: &mut Pipe, i: usize, j: usize) -> &Punch {
    let id = node(p, j);
    &p.core(i).unwrap().peers.get(&id).unwrap().punch
}

/// The records node `i` sealed so far.
fn sealed(p: &mut Pipe, i: usize) -> Vec<LinkRecord> {
    let core = p.core(i).unwrap();
    core.sealed.iter().map(|(_, r)| r.clone()).collect()
}

fn lists(p: &mut Pipe, i: usize) -> Vec<u64> {
    let all = sealed(p, i);
    all.into_iter()
        .filter_map(|r| match r {
            LinkRecord::Candidates { seq, .. } => Some(seq),
            _ => None,
        })
        .collect()
}

fn acks(p: &mut Pipe, i: usize) -> Vec<u64> {
    let all = sealed(p, i);
    all.into_iter()
        .filter_map(|r| match r {
            LinkRecord::CandidatesAck(seq) => Some(seq),
            _ => None,
        })
        .collect()
}

/// Raw `DATA` flights node `i` sent to a public address of node `j`'s NAT: punch pings,
/// and the tick pings of a direct path.
fn raw_to(p: &Pipe, i: usize, j: usize) -> Vec<Duration> {
    let (from, to) = (p.public_ip(i).unwrap(), p.public_ip(j).unwrap());
    p.log()
        .iter()
        .filter(|f| {
            f.from.ip() == from && f.to.ip() == to && inner(&f.bytes).first() == Some(&DATA)
        })
        .map(|f| f.at)
        .collect()
}

/// Drops every datagram between the two NATs' public IPs: the direct path only.
fn cut_direct(p: &mut Pipe, a: usize, b: usize) {
    let (x, y) = (p.public_ip(a).unwrap(), p.public_ip(b).unwrap());
    p.set_filter(move |f: &Flight| {
        let ends = [f.from.ip(), f.to.ip()];
        if ends.contains(&x) && ends.contains(&y) {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
}

/// Rule 31: two port-preserving NATs punch; each side's `PONG` makes the direct path, and
/// the selector moves to it after 2 better rounds (rule 22).
#[test]
fn a_punch_pong_creates_a_direct_path() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    assert_eq!(kind(&mut p, a, b), PathKind::Relay);
    p.run_for(4 * SEC);
    for (i, j) in [(a, b), (b, a)] {
        let direct = paths(&mut p, i, j);
        assert!(
            direct
                .iter()
                .any(|q| matches!(q, Path::Direct(d) if d.ip() == p.public_ip(j).unwrap())),
            "case={i}: {direct:?}"
        );
        assert_eq!(kind(&mut p, i, j), PathKind::Direct, "case={i}");
    }
}

/// Rules 28, 29: one exchange ends after at most 3 distinct lists, each acked.
#[test]
fn a_candidates_exchange_ends_after_3_lists() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(20 * SEC);
    let (la, lb) = (lists(&mut p, a), lists(&mut p, b));
    let mut distinct: Vec<u64> = la.iter().chain(&lb).copied().collect();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(
        (1..=3).contains(&distinct.len()),
        "case=lists: {distinct:?}"
    );
    let (ka, kb) = (acks(&mut p, a), acks(&mut p, b));
    for seq in &la {
        assert!(kb.contains(seq), "case=a's {seq} acked");
    }
    for seq in &lb {
        assert!(ka.contains(seq), "case=b's {seq} acked");
    }
}

/// Rule 28: a changed list within 5 s of the last accepted one is refused, unacked and
/// unread; its resends outlast the limit and are then accepted.
#[test]
fn a_refused_list_gets_no_ack() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    let before = punch_of(&mut p, b, a).cands.clone();
    let now = p.now();
    let idb = node(&p, b);
    let core = p.core(a).unwrap();
    core.set_lan(vec!["192.0.2.9:4000".parse().unwrap()]);
    core.announce(now, idb);
    let seq = *lists(&mut p, a).last().unwrap();
    p.run_for(Duration::from_millis(500));
    assert!(!acks(&mut p, b).contains(&seq), "case=refused, unacked");
    assert_eq!(punch_of(&mut p, b, a).cands, before, "case=unread");
    p.run_for(6 * SEC);
    assert!(
        acks(&mut p, b).contains(&seq),
        "case=a resend after 5 s is acked"
    );
    assert!(
        punch_of(&mut p, b, a)
            .cands
            .contains(&"192.0.2.9:4000".parse().unwrap())
    );
}

/// Rule 28: an unacked list is resent with the same `seq` every `TICK`, at most 6 times.
#[test]
fn a_lost_candidates_is_resent_until_acked() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, false);
    // `b` is not connected: it drops `a`'s list unacked (rule 29).
    hold(&mut p, a, b);
    p.run_for(10 * SEC);
    let sent = lists(&mut p, a);
    assert_eq!(sent.len(), 7, "case=1 + 6 resends: {sent:?}");
    assert!(sent.iter().all(|s| *s == sent[0]));
    assert!(acks(&mut p, b).is_empty());
    hold(&mut p, b, a);
    p.run_for(SEC);
    assert!(
        acks(&mut p, a).iter().chain(&acks(&mut p, b)).count() >= 2,
        "case=acked"
    );
    let n = lists(&mut p, a).len();
    p.run_for(10 * SEC);
    assert_eq!(lists(&mut p, a).len(), n, "case=no resend once acked");
}

/// Rule 30, invariant 8: a round sends 1 punch `PING` per `PUNCH_INTERVAL` per candidate
/// for `PUNCH_BUDGET`, then none until the next round.
#[test]
fn a_punch_round_ends_at_its_budget() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    let start = p.now();
    p.run_for(25 * SEC);
    let pings = raw_to(&p, a, b);
    let cands = punch_of(&mut p, a, b).cands.len();
    assert_eq!(cands, 1, "case=the observed address only");
    let budget = (PUNCH_BUDGET.as_millis() / PUNCH_INTERVAL.as_millis()) as usize;
    assert!(
        (budget - 2..=budget + 1).contains(&pings.len()),
        "case=pings {}",
        pings.len()
    );
    let last = pings.iter().max().unwrap();
    assert!(
        *last <= start + PUNCH_BUDGET + SEC,
        "case=late ping at {last:?}"
    );
}

/// Rules 30, 38: a round's pings stop when the QUIC connection goes.
#[test]
fn a_punch_round_stops_with_the_connection() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    release(&mut p, a, b);
    let cut = p.now();
    p.run_for(10 * SEC);
    let late = raw_to(&p, a, b)
        .into_iter()
        .filter(|t| *t > cut + Duration::from_millis(20))
        .count();
    assert_eq!(late, 0);
}

/// 16-link-handshake.md, rule 38, invariant 15: a grace or dial hold never punches nor
/// sends a list, whatever asks it to: an announce, a list from the peer, a round, a
/// registration and a dead path.
#[test]
fn a_grace_peer_never_punches() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, false);
    let (ida, idb) = (node(&p, a), node(&p, b));
    let now = p.now();
    let list = Candidates::try_new(vec![SocketAddr::from(([198, 51, 100, 8], 9))]).unwrap();
    for (i, j, id) in [(a, b, idb), (b, a, ida)] {
        let peer = peer(&mut p, i, j).unwrap();
        let core = p.core(i).unwrap();
        assert!(core.peers.get(&id).unwrap().held(now), "case={i}: in grace");
        core.set_lan(vec![SocketAddr::from(([192, 0, 2, 1], 4000))]);
        core.announce(now, id);
        core.on_candidates(now, id, u64::MAX, &list);
        core.start_round(now, id);
        core.punch_tick(now);
        assert!(core.status(peer).is_some());
    }
    p.run_for(40 * SEC);
    assert!(lists(&mut p, a).is_empty() && lists(&mut p, b).is_empty());
    assert!(acks(&mut p, a).is_empty() && acks(&mut p, b).is_empty());
    assert!(punch_of(&mut p, b, a).cands.is_empty());
    assert!(raw_to(&p, a, b).is_empty() && raw_to(&p, b, a).is_empty());
    assert_eq!(kind(&mut p, a, b), PathKind::Relay);
}

/// Rules 21, 35, invariant 2: a dead current direct path fails over to the relay in the
/// step it dies, and is removed then: no instant shows a dead current path, and the next
/// QUIC datagram goes to the relay.
#[test]
fn a_dead_current_path_fails_over_in_the_same_step() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct);
    let direct = direct_of(&mut p, a, b);
    let pb = peer(&mut p, a, b).unwrap();
    cut_direct(&mut p, a, b);
    let cut = p.now();
    loop {
        p.run_for(Duration::from_millis(5));
        assert!(
            p.now() - cut <= 4 * SEC,
            "case=the direct path died within 4 s"
        );
        let (current, alive, ..) = current_of(&mut p, a, b);
        let idb = node(&p, b);
        let core = p.core(a).unwrap();
        let peer = core.peers.get(&idb).unwrap();
        let dead = peer.probes.get(&direct).is_some_and(PathPing::dead);
        assert!(!(current == Some(direct) && dead), "case=dead and current");
        if !peer.paths.contains(&direct) {
            assert!(
                matches!(current, Some(Path::Relay(_))) && alive,
                "case=failover"
            );
            break;
        }
        assert_eq!(current, Some(direct), "case=no failover before death");
    }
    let mark = p.log().len();
    p.send_quic(a, pb, &[0x41; 40]);
    let to = p.log()[mark..].last().map(|f| f.to);
    let relay = paths(&mut p, a, b)
        .into_iter()
        .find(|q| matches!(q, Path::Relay(_)));
    assert_eq!(
        to,
        relay.map(Path::addr),
        "case=the next datagram goes to the relay"
    );
}

/// Rule 35: a dead direct path that is not current is removed; its address stays a
/// candidate.
#[test]
fn a_dead_direct_path_that_is_not_current_is_removed() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    let idb = node(&p, b);
    let relay = paths(&mut p, a, b)
        .into_iter()
        .find(|q| matches!(q, Path::Relay(_)));
    p.core(a).unwrap().peers.get_mut(&idb).unwrap().current = relay;
    cut_direct(&mut p, a, b);
    p.run_for(4 * SEC);
    assert!(
        !paths(&mut p, a, b)
            .iter()
            .any(|q| matches!(q, Path::Direct(_)))
    );
    assert_eq!(
        punch_of(&mut p, a, b).cands.len(),
        1,
        "case=still a candidate"
    );
}

/// Rules 30, 35, invariant 11: a dead direct path starts a punch round, at most one per
/// 30 s; with the NAT mapping the same port again it returns to direct.
#[test]
fn a_dead_direct_path_starts_a_punch_round() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    cut_direct(&mut p, a, b);
    p.run_for(4 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Relay);
    let due = punch_of(&mut p, a, b).due;
    assert!(due.is_some(), "case=a round waits for the 30 s gap");
    p.clear_filter();
    p.run_for(30 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct, "case=back to direct");
}

/// Rules 30, 31, Limitations 9: a port-preserving NAT that reboots, with the direct path
/// down meanwhile, returns to direct after the next round; a per-destination one stays on
/// the relay, which never drops.
#[test]
fn a_port_preserving_nat_reset_returns_to_direct() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct);
    cut_direct(&mut p, a, b);
    p.reset_nat(b);
    p.run_for(4 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Relay);
    p.clear_filter();
    p.run_for(35 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct);
    assert_eq!(kind(&mut p, b, a), PathKind::Direct);
}

/// Rules 32–34, invariant 7: a list outside the session never makes a candidate: neither a
/// plain record on the wire, nor one from a peer that is not connected.
#[test]
fn a_candidates_outside_the_session_never_enters_the_path_list() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, false);
    let target = SocketAddr::from(([198, 51, 100, 7], 9));
    let mut plain = Vec::new();
    LinkRecord::Candidates {
        seq: u64::MAX,
        list: Candidates::try_new(vec![target]).unwrap(),
    }
    .encode(&mut plain);
    let to = SocketAddr::new(p.public_ip(b).unwrap(), 4000);
    p.inject(target, to, plain);
    hold(&mut p, a, b);
    p.run_for(3 * SEC);
    assert!(
        punch_of(&mut p, b, a).cands.is_empty(),
        "case=not connected"
    );
    assert!(!paths(&mut p, b, a).iter().any(|q| q.addr() == target));
}

/// Rule 32, invariant 7: a stale `seq` is dropped unacked; a resend of the last one is
/// acked but changes nothing.
#[test]
fn a_replayed_or_stale_candidates_is_dropped() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(3 * SEC);
    let ida = node(&p, a);
    let seq = punch_of(&mut p, b, a).seq_in.unwrap();
    let before = punch_of(&mut p, b, a).cands.clone();
    let other = Candidates::try_new(vec![SocketAddr::from(([198, 51, 100, 7], 9))]).unwrap();
    let n = acks(&mut p, b).len();
    let now = p.now() + 10 * SEC;
    let core = p.core(b).unwrap();
    core.on_candidates(now, ida, seq - 1, &other);
    assert_eq!(acks(&mut p, b).len(), n, "case=stale: no ack");
    let core = p.core(b).unwrap();
    core.on_candidates(now, ida, seq, &other);
    assert_eq!(acks(&mut p, b).len(), n + 1, "case=resend: acked");
    assert_eq!(punch_of(&mut p, b, a).cands, before, "case=unchanged");
}

fn config() -> Config {
    Config {
        cases: 24,
        rng_seed: RngSeed::Fixed(0x9a7c_4011),
        ..Config::default()
    }
}

/// One step of the volume property: what happens, then how long the pipe runs.
#[derive(Debug, Clone)]
enum Step {
    Announce,
    Release,
    Hold,
    Cut,
    Heal,
}

fn step() -> impl Strategy<Value = (Step, u64)> {
    let kind = prop_oneof![
        Just(Step::Announce),
        Just(Step::Release),
        Just(Step::Hold),
        Just(Step::Cut),
        Just(Step::Heal),
    ];
    (kind, 1..20_u64)
}

proptest! {
    #![proptest_config(config())]

    /// 16-link-handshake.md invariant 15; rule 30: whatever the events, punch pings come
    /// in rounds at least 30 s apart, each at most `MAX_CANDIDATES × 50` long, and none
    /// while the peer is not connected.
    #[test]
    fn punch_volume_stays_bounded(steps in proptest::collection::vec(step(), 1..12)) {
        let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PortPreserving, true);
        let mut held = true;
        let mut unheld: Vec<(Duration, Duration)> = Vec::new();
        for (s, secs) in steps {
            let now = p.now();
            match s {
                Step::Announce => {
                    let idb = node(&p, b);
                    p.core(a).unwrap().announce(now, idb);
                }
                Step::Release if held => {
                    release(&mut p, a, b);
                    held = false;
                }
                Step::Hold if !held => {
                    hold(&mut p, a, b);
                    held = true;
                }
                Step::Cut => cut_direct(&mut p, a, b),
                Step::Heal => p.clear_filter(),
                Step::Release | Step::Hold => {}
            }
            let start = p.now();
            p.run_for(Duration::from_secs(secs));
            if !held {
                unheld.push((start + Duration::from_millis(20), p.now()));
            }
        }
        let pings = raw_to(&p, a, b);
        for t in &pings {
            prop_assert!(!unheld.iter().any(|(s, e)| t > s && t <= e), "ping at {t:?} unheld");
        }
        let starts = punch_of(&mut p, a, b).starts.clone();
        for w in starts.windows(2) {
            prop_assert!(w[1] >= w[0] + ROUND_GAP, "rounds {:?} closer than 30 s", w);
        }
        let per_round = MAX_CANDIDATES * (PUNCH_BUDGET.as_millis() / PUNCH_INTERVAL.as_millis()) as usize;
        let flight = Duration::from_millis(10);
        for s in &starts {
            let n = pings.iter().filter(|t| **t >= *s && **t <= *s + PUNCH_BUDGET + flight).count();
            prop_assert!(n <= per_round, "round at {s:?}: {n} pings");
        }
        for t in &pings {
            let inside = starts.iter().any(|s| t >= s && *t <= *s + PUNCH_BUDGET + flight);
            prop_assert!(inside, "ping at {t:?} outside every round");
        }
    }
}

/// Rule 10, invariant 2: a cut direct path dies 2–3 s after the failure, by tick phase.
#[test]
fn two_missed_pings_mark_the_path_dead_within_3_s() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    let idb = node(&p, b);
    let direct = paths(&mut p, a, b)
        .into_iter()
        .find(|q| matches!(q, Path::Direct(_)));
    let direct = direct.unwrap();
    cut_direct(&mut p, a, b);
    let cut = p.now();
    let dead = |p: &mut Pipe| {
        let peer = p.core(a).unwrap().peers.get(&idb).unwrap();
        !peer.paths.contains(&direct) || peer.probes.get(&direct).is_some_and(PathPing::dead)
    };
    while !dead(&mut p) {
        p.run_for(Duration::from_millis(10));
        assert!(p.now() - cut <= 3 * SEC, "case=alive past 3 s");
    }
    assert!(
        p.now() - cut >= 2 * SEC - Duration::from_millis(20),
        "case=dead too soon"
    );
}

/// One step of the selector properties: cut or heal the direct path, then run.
fn cuts() -> impl Strategy<Value = Vec<(bool, u64)>> {
    proptest::collection::vec((any::<bool>(), 200..6_000_u64), 1..14)
}

/// Cuts, then runs: 0 heals, 1 cuts the direct path, 2 cuts node `a` off entirely.
fn outages() -> impl Strategy<Value = Vec<(u8, u64)>> {
    proptest::collection::vec((0..3_u8, 200..6_000_u64), 1..14)
}

/// Drops every datagram to or from node `i`'s NAT: no path of it lives.
fn cut_all(p: &mut Pipe, i: usize) {
    let x = p.public_ip(i).unwrap();
    p.set_filter(move |f: &Flight| {
        if f.from.ip() == x || f.to.ip() == x {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
}

/// The path node `a` holds as current for `b`, and whether it and any path are alive.
fn current_of(p: &mut Pipe, a: usize, b: usize) -> (Option<Path>, bool, bool, bool) {
    let idb = node(p, b);
    let core = p.core(a).unwrap();
    let current = core.current_path(&idb);
    let peer = core.peers.get(&idb).unwrap();
    let ping = |q: &Path| peer.probes.get(q).copied().unwrap_or_default();
    let any = peer.paths.iter().any(|q| ping(q).alive());
    let cur = current.map(|q| ping(&q));
    let alive = cur.is_some_and(|c| c.alive());
    let new = cur.is_some_and(|c| !c.alive() && !c.dead());
    (current, alive, any, new)
}

proptest! {
    #![proptest_config(config())]

    /// Invariant 1: while some path is alive and `current` is not new, `current` is alive;
    /// a `PONG` between ticks may revive another path first, so a lapse never outlasts
    /// one `TICK` (the next `select`).
    #[test]
    fn current_is_alive_while_some_path_is(series in cuts()) {
        let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
        let mut lapse = Duration::ZERO;
        for (cut, ms) in series {
            if cut { cut_direct(&mut p, a, b) } else { p.clear_filter() }
            let end = p.now() + Duration::from_millis(ms);
            while p.now() < end {
                p.run_for(Duration::from_millis(50));
                let (_, alive, any, new) = current_of(&mut p, a, b);
                lapse = if any && !new && !alive { lapse + Duration::from_millis(50) } else { Duration::ZERO };
                prop_assert!(lapse <= TICK + Duration::from_millis(50), "lapse {lapse:?} at {:?}", p.now());
            }
        }
    }

    /// Invariant 1: while the current path is alive, the status RTT is the min of its last
    /// 3 samples; with no path alive the peer is stalled and has none.
    #[test]
    fn latency_is_known_while_a_path_is_alive(series in outages()) {
        let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
        let pb = peer(&mut p, a, b).unwrap();
        let idb = node(&p, b);
        for (cut, ms) in series {
            match cut {
                0 => p.clear_filter(),
                1 => cut_direct(&mut p, a, b),
                _ => cut_all(&mut p, a),
            }
            let end = p.now() + Duration::from_millis(ms);
            while p.now() < end {
                p.run_for(Duration::from_millis(50));
                let (current, alive, any, _) = current_of(&mut p, a, b);
                let core = p.core(a).unwrap();
                let rtt = core.status(pb).unwrap().path().rtt();
                let peer = core.peers.get(&idb).unwrap();
                let min = current.and_then(|c| peer.probes.get(&c)).and_then(|q| q.rtt());
                if alive {
                    prop_assert!(rtt > Duration::ZERO && Some(rtt) == min, "rtt {rtt:?} vs {min:?}");
                }
                if !any {
                    prop_assert_eq!(rtt, Duration::ZERO);
                }
            }
        }
    }

    /// Invariant 5: each QUIC datagram goes on the path the core holds as current when it
    /// is sent, raw to a direct path or in a `SEND` to the relay.
    #[test]
    fn packets_follow_the_cores_latest_route(series in cuts()) {
        let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
        let pb = peer(&mut p, a, b).unwrap();
        for (cut, ms) in series {
            if cut { cut_direct(&mut p, a, b) } else { p.clear_filter() }
            p.run_for(Duration::from_millis(ms));
            let (current, ..) = current_of(&mut p, a, b);
            let mark = p.log().len();
            p.send_quic(a, pb, &[0x41; 40]);
            let sent: Vec<SocketAddr> = p.log()[mark..].iter().map(|f| f.to).collect();
            let want = current.unwrap().addr();
            prop_assert!(sent.last() == Some(&want), "sent to {sent:?}, current {current:?}");
        }
    }
}

/// The direct path node `i` holds to node `j`.
fn direct_of(p: &mut Pipe, i: usize, j: usize) -> Path {
    paths(p, i, j)
        .into_iter()
        .find(|q| matches!(q, Path::Direct(_)))
        .unwrap()
}

/// An `UNKNOWN_INDEX` naming node `i`'s session with `j`, from `j`'s direct address to
/// `i`'s, as an off-path attacker who spoofs `j` would send it.
fn spoof_unknown_index(p: &mut Pipe, i: usize, j: usize) {
    let now = p.now();
    let idj = node(p, j);
    let (_, remote) = p.core(i).unwrap().send_pair(now, &idj).unwrap();
    let mut msg = Vec::new();
    lattice_relay_proto::LinkMsg::UnknownIndex(remote).encode(&mut msg);
    let (from, to) = (direct_of(p, i, j).addr(), direct_of(p, j, i).addr());
    p.inject(from, to, msg);
}

/// 16-link-handshake.md, rule 23, invariant 10: a forged `UNKNOWN_INDEX` on a direct path
/// whose peer still answers never knocks the pair off direct: the path is suspect, a
/// `PING` on it comes back sealed, and it stays current.
#[test]
fn a_forged_unknown_index_keeps_the_direct_path() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct);
    let direct = direct_of(&mut p, a, b);
    spoof_unknown_index(&mut p, a, b);
    for _ in 0..30 {
        p.run_for(Duration::from_millis(50));
        assert_eq!(
            kind(&mut p, a, b),
            PathKind::Direct,
            "case=at {:?}",
            p.now()
        );
    }
    assert!(paths(&mut p, a, b).contains(&direct));
}

/// Rule 23 on a direct path: an `UNKNOWN_INDEX` moves no path itself; its re-handshake
/// does. When the peer no longer answers there (a restart), only the relay `INIT` gets its
/// authenticated `RESP`, and that session takes the pair to the relay at once, long before
/// 2 missed pings would.
#[test]
fn a_rekey_that_fails_on_the_direct_path_moves_to_the_relay() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    spoof_unknown_index(&mut p, a, b);
    cut_direct(&mut p, a, b);
    p.run_for(Duration::from_millis(300));
    assert_eq!(kind(&mut p, a, b), PathKind::Relay);
}

/// Node `i` punches `addr`, a candidate of `j`, and `j` answers it: a direct path.
fn punch_answered(p: &mut Pipe, i: usize, j: usize, addr: SocketAddr) {
    let now = p.now();
    let idj = node(p, j);
    let core = p.core(i).unwrap();
    core.raw_ping(now, idj, addr);
    let t = core
        .peers
        .get(&idj)
        .unwrap()
        .punch
        .last_stamp(addr)
        .unwrap();
    let origin = lattice_link_session::origin::Origin::direct(addr);
    core.on_pong(now + Duration::from_millis(5), idj, origin, t);
}

/// 16-link-handshake.md, rule 37: however many candidates answer, a direct path never
/// pushes a relay path out; direct paths have their own cap.
#[test]
fn many_answering_candidates_never_evict_the_relay_path() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    for k in 1..=6_u8 {
        punch_answered(&mut p, a, b, SocketAddr::from(([198, 51, 100, k], 7000)));
    }
    let all = paths(&mut p, a, b);
    assert!(
        all.iter().any(|q| matches!(q, Path::Relay(_))),
        "case=relay kept: {all:?}"
    );
    let directs = all.iter().filter(|q| matches!(q, Path::Direct(_))).count();
    assert!((1..=MAX_DIRECT_PATHS).contains(&directs), "case={directs}");
}

/// An authenticated `PING` from `addr` as node `i`'s session with `j` receives it.
fn ping_from(p: &mut Pipe, i: usize, j: usize, addr: SocketAddr, t: u64) {
    let now = p.now();
    let idj = node(p, j);
    let core = p.core(i).unwrap();
    let (index, _) = core.send_pair(now, &idj).unwrap();
    let origin = lattice_link_session::origin::Origin::direct(addr);
    core.on_ping(now, (index, idj), origin, t);
}

/// The `PING`s and `PONG`s node `i` sealed from index `from` on.
fn pings_pongs(p: &mut Pipe, i: usize, from: usize) -> (usize, usize) {
    let all = sealed(p, i);
    let tail = all.get(from..).unwrap_or_default();
    let pings = tail
        .iter()
        .filter(|r| matches!(r, LinkRecord::Ping(_)))
        .count();
    let pongs = tail
        .iter()
        .filter(|r| matches!(r, LinkRecord::Pong(_)))
        .count();
    (pings, pongs)
}

/// 16-link-handshake.md, rule 37: sealed `PING`s from many new addresses of a connected
/// peer (only the peer can seal them) each get a `PONG` and a `PING` back, and the stamps
/// those `PING`s wait on stay capped.
#[test]
fn ping_back_stamps_stay_capped() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    let mark = sealed(&mut p, a).len();
    for k in 0..50_u16 {
        ping_from(
            &mut p,
            a,
            b,
            SocketAddr::from(([198, 51, 100, 1], 9000 + k)),
            7,
        );
    }
    assert_eq!(pings_pongs(&mut p, a, mark), (50, 50));
    let backs = punch_of(&mut p, a, b).backs.len();
    assert_eq!(backs, MAX_BACKS, "case=stamps capped");
}

/// Rules 31, 37: a `PONG` makes a path from a ping-back only with its exact `t`; a punch
/// round does not forget the ping-back stamps.
#[test]
fn a_ping_back_pong_needs_its_exact_t() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    let new = SocketAddr::from(([198, 51, 100, 3], 5000));
    let idb = node(&p, b);
    ping_from(&mut p, a, b, new, 1);
    let t0 = punch_of(&mut p, a, b).backs.back().unwrap().1;
    p.run_for(TICK);
    ping_from(&mut p, a, b, new, 2);
    let origin = lattice_link_session::origin::Origin::direct(new);
    let now = p.now() + 40 * SEC;
    let core = p.core(a).unwrap();
    core.start_round(now, idb);
    core.on_pong(now, idb, origin, t0 + 1);
    assert!(
        !paths(&mut p, a, b).contains(&Path::Direct(new)),
        "case=t between"
    );
    let core = p.core(a).unwrap();
    core.on_pong(now, idb, origin, t0);
    assert!(
        paths(&mut p, a, b).contains(&Path::Direct(new)),
        "case=exact t"
    );
}

/// 16-link-handshake.md, rule 40: the candidate index finds a connected peer's candidate
/// and forgets an address its new list drops.
#[test]
fn the_candidate_index_follows_the_lists() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    let ida = node(&p, a);
    let (x, y) = (
        SocketAddr::from(([198, 51, 100, 4], 1)),
        SocketAddr::from(([198, 51, 100, 5], 1)),
    );
    let now = p.now() + 10 * SEC;
    let core = p.core(b).unwrap();
    core.on_candidates(
        now,
        ida,
        u64::MAX - 1,
        &Candidates::try_new(vec![x]).unwrap(),
    );
    assert_eq!(core.peers.candidate_of(x), Some(ida));
    let later = now + 10 * SEC;
    core.on_candidates(later, ida, u64::MAX, &Candidates::try_new(vec![y]).unwrap());
    assert_eq!(core.peers.candidate_of(x), None);
    assert_eq!(core.peers.candidate_of(y), Some(ida));
}

/// Rule 27: received candidates drop loopback, IPv4 link-local and duplicate addresses.
#[test]
fn received_candidates_drop_loopback_link_local_and_duplicates() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    let ida = node(&p, a);
    let good = SocketAddr::from(([198, 51, 100, 7], 9));
    let list = vec![
        SocketAddr::from(([127, 0, 0, 1], 9)),
        SocketAddr::from(([169, 254, 3, 4], 9)),
        "[::1]:9".parse().unwrap(),
        good,
        good,
    ];
    let now = p.now() + 10 * SEC;
    let core = p.core(b).unwrap();
    core.on_candidates(now, ida, u64::MAX, &Candidates::try_new(list).unwrap());
    assert_eq!(punch_of(&mut p, b, a).cands, vec![good]);
}

/// Rule 30: a stopped round forgets its stamps; a late `PONG` to one makes no path.
#[test]
fn a_stopped_round_forgets_its_stamps() {
    let (mut p, a, b) = pair(Mapping::PerDestination, Mapping::PerDestination, true);
    p.run_for(SEC);
    let cand = punch_of(&mut p, a, b).cands[0];
    let t = punch_of(&mut p, a, b).last_stamp(cand).unwrap();
    release(&mut p, a, b);
    assert_eq!(punch_of(&mut p, a, b).last_stamp(cand), None);
    let idb = node(&p, b);
    let now = p.now();
    let origin = lattice_link_session::origin::Origin::direct(cand);
    p.core(a).unwrap().on_pong(now, idb, origin, t);
    assert!(!paths(&mut p, a, b).contains(&Path::Direct(cand)));
}

/// Rule 23: our re-handshake on the direct path and the relay meets the peer's own `INIT`
/// through the relay. The session we answer as responder is no sign that ours failed on
/// the direct path: the pair stays direct.
#[test]
fn crossing_relay_inits_keep_a_live_direct_path() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct);
    let x = p.public_ip(a).unwrap();
    // `a`'s own `INIT`s never arrive, raw or through the relay.
    p.set_filter(move |f: &Flight| {
        if f.from.ip() == x && inner(&f.bytes).first() == Some(&INIT) {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let (ida, idb) = (node(&p, a), node(&p, b));
    let relay = paths(&mut p, b, a)
        .into_iter()
        .find(|q| matches!(q, Path::Relay(_)))
        .unwrap();
    let now = p.now();
    p.core(a).unwrap().start_attempt(now, idb, None);
    p.core(b).unwrap().send_init(now, ida, relay);
    p.run_for(Duration::from_millis(1500));
    let sessions = p.core(a).unwrap().peers.get(&idb).unwrap().sessions.len();
    assert!(sessions >= 2, "case=b's session confirmed at a");
    assert_eq!(kind(&mut p, a, b), PathKind::Direct);
}

/// Rule 23, invariant 10: X's current path is D1 and D2 is a second live direct path. A
/// forged `UNKNOWN_INDEX` from D2 starts a re-handshake there; when it confirms on D2, ours
/// or the peer's, the current path stays D1 (D2 was already a path, so it proves nothing).
#[test]
fn a_forged_unknown_index_from_a_second_live_path_keeps_the_current_one() {
    let (mut p, a, b) = pair(Mapping::PortPreserving, Mapping::PortPreserving, true);
    p.run_for(5 * SEC);
    let d1 = direct_of(&mut p, a, b);
    let d2 = SocketAddr::from(([198, 51, 100, 21], 7000));
    punch_answered(&mut p, a, b, d2);
    let idb = node(&p, b);
    let now = p.now();
    let core = p.core(a).unwrap();
    let peer = core.peers.get(&idb).unwrap();
    assert!(peer.paths.contains(&Path::Direct(d2)), "case=D2 live");
    assert_eq!(core.current_path(&idb), Some(d1));
    let (_, remote) = core.send_pair(now, &idb).unwrap();
    let origin = lattice_link_session::origin::Origin::direct(d2);
    core.on_unknown_index(now, origin, remote);
    assert_eq!(core.current_path(&idb), Some(d1), "case=the word alone");
    for ours in [true, false] {
        core.adopt(now, idb, Path::Direct(d2), (ours, true));
        assert_eq!(
            core.current_path(&idb),
            Some(d1),
            "case=confirmed on D2, ours={ours}"
        );
    }
}
