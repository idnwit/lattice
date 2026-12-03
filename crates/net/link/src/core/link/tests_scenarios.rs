//! The recovery scenarios on `LinkCore` and `harness::Pipe` (11-recovery-scenarios.md;
//! 10-netcore.md, invariant 12; 16-link-handshake.md, rule 26), ported from `NetCore` with
//! D64 step 6. Node `a` is the deck, `b` the worker, both homed at relay `r` and holding
//! each other.

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::tests::{INIT, Pipe, peer, reach_at, sent};
use super::tests_ping::{registers, relay_pair, statuses};
use super::*;
use crate::harness::Fate;
use lattice_relay_proto::{REGISTER_RETRY, RelayMsg, decode};
use proptest::prelude::*;

/// `a` is up: pinged for a while, every status read so far.
fn up() -> (Pipe, usize, usize) {
    let (mut p, _, a, b) = relay_pair();
    p.run_for(Duration::from_secs(3));
    statuses(&mut p, a);
    (p, a, b)
}

/// Whether some status was unhealthy.
fn stalled(all: &[(LinkStatus, bool)]) -> bool {
    all.iter().any(|(s, _)| !s.healthy())
}

/// Runs `p` until `a` shows a healthy poke, at most `limit`: how long it took. Every status
/// read goes to `seen`.
fn until_poked(
    p: &mut Pipe,
    a: usize,
    limit: Duration,
    seen: &mut Vec<(LinkStatus, bool)>,
) -> Option<Duration> {
    let start = p.now();
    while p.now() - start < limit {
        p.run_for(Duration::from_millis(5));
        let now = statuses(p, a);
        let poked = now.iter().any(|(s, poke)| s.healthy() && *poke);
        seen.extend(now);
        if poked {
            return Some(p.now() - start);
        }
    }
    None
}

/// An OS network change on `a` with the relay `rtt` away: re-registered and poked within
/// 3 relay round trips, never stalled (S1, S2).
fn switch(rtt: Duration) {
    let (mut p, a, _) = up();
    p.set_delay(rtt / 2);
    let before = registers(&p, a);
    p.feed(a, Input::NetworkChanged);
    let mut seen = Vec::new();
    let took = until_poked(&mut p, a, Duration::from_secs(2), &mut seen).expect("poked");
    assert!(registers(&p, a) > before, "case=re-registered");
    assert!(took <= rtt * 3, "case=poke after {took:?}");
    p.run_for(Duration::from_secs(3));
    seen.extend(statuses(&mut p, a));
    assert!(!stalled(&seen), "case=never stalled: {seen:?}");
}

#[test]
fn s1_wifi_switch() {
    switch(Duration::from_millis(60));
}

#[test]
fn s2_wifi_to_cellular() {
    switch(Duration::from_millis(160));
}

/// S3: the deck's NAT rebinds with no OS event. The relay forwards to the old mapping, so
/// nothing reaches `a` until its next `REGISTER` (from the new mapping). Its relay path
/// dies after 2 missed pings, re-registers, and heals with a poke within 5 s. Needs no
/// punching (D64 step 7): it runs on the relay path only.
#[test]
fn s3_nat_rebinding() {
    let (mut p, a, _) = up();
    let a_addr = p.addr(a).unwrap();
    let mut rebound = false;
    p.set_filter(move |f| {
        if f.from == a_addr && matches!(decode(&f.bytes), Ok(RelayMsg::Register { .. })) {
            rebound = true;
        }
        if f.to == a_addr && !rebound {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let mut seen = Vec::new();
    let took = until_poked(&mut p, a, Duration::from_secs(5), &mut seen).expect("healed");
    assert!(took >= TICK, "case=no OS event: a tick finds it");
    assert!(stalled(&seen), "case=stalled first: {seen:?}");
}

/// Every send of `a` fails with `kind`; nothing reaches it.
fn fail_sends(p: &mut Pipe, a: usize, kind: FailKind) {
    let a_addr = p.addr(a).unwrap();
    p.set_filter(move |f| {
        if f.from == a_addr {
            Fate::Fail(kind)
        } else if f.to == a_addr {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
}

/// S5: a 5-minute outage. `a` stalls and its connection ends, so it releases `b`. After the
/// network comes back, `a` registers and reaches `b` again through the relay within 2 s.
#[test]
fn s5_long_outage() {
    let (mut p, r, a, b) = relay_pair();
    p.run_for(Duration::from_secs(3));
    statuses(&mut p, a);
    fail_sends(&mut p, a, FailKind::Unreachable);
    p.feed(a, Input::NetworkChanged);
    p.run_for(Duration::from_secs(180));
    assert!(stalled(&statuses(&mut p, a)), "case=stalled");
    let (now, pb) = (p.now(), peer(&mut p, a, b).unwrap());
    p.core(a).unwrap().release(now, pb);
    p.run_for(Duration::from_secs(120));
    p.clear_filter();
    let start = p.now();
    p.feed(a, Input::NetworkChanged);
    let (relay, _) = p.relay(r).unwrap();
    reach_at(&mut p, a, b, relay, None).expect("reached again");
    assert!(p.now() - start <= Duration::from_secs(2), "case=TTR");
}

/// 10-netcore.md rule 9, invariant 5; 16-link-handshake.md rule 26: a wall clock jump of
/// `WAKE_JUMP` or more on any input, a stray datagram here, is a wake. It re-registers at
/// once and ends the sessions older than `REJECT_AFTER` by the wall clock; a smaller jump
/// does neither.
#[test]
fn a_wall_clock_jump_on_any_event_is_a_wake() {
    let (mut p, a, b) = up();
    let (a_addr, b_id) = (p.addr(a).unwrap(), p.id(b).unwrap());
    let stray = |p: &mut Pipe| {
        p.inject("192.0.2.9:9".parse().unwrap(), a_addr, vec![0xff; 8]);
        p.run_for(Duration::from_millis(15));
    };
    let pair = |p: &mut Pipe| {
        let now = p.now();
        p.core(a).unwrap().send_pair(now, &b_id)
    };
    let (before, regs) = (pair(&mut p).unwrap(), registers(&p, a));
    p.skew_wall(3_000);
    stray(&mut p);
    assert_eq!(
        pair(&mut p),
        Some(before),
        "case=a small jump keeps the session"
    );
    assert_eq!(
        registers(&p, a),
        regs,
        "case=a small jump registers nothing"
    );
    p.skew_wall(600_000);
    stray(&mut p);
    assert_ne!(pair(&mut p), Some(before), "case=a wake ends the session");
    assert!(registers(&p, a) > regs, "case=a wake registers");
}

/// S6: after 10 minutes asleep, the first tick is a wake: it registers and ends `a`'s
/// session to `b`. Wi-Fi joins: the `REG_OK` rekeys the held peer, and its handshake pokes
/// within 2 s.
#[test]
fn s6_sleep_wake() {
    let (mut p, a, b) = up();
    let b_id = p.id(b).unwrap();
    let now = p.now();
    let before = p.core(a).unwrap().send_pair(now, &b_id).unwrap();
    let (asleep, regs) = (sent(&p, INIT).len(), registers(&p, a));
    p.skew_wall(600_000);
    p.run_for(TICK);
    assert!(registers(&p, a) > regs, "case=the wake registers");
    let start = p.now();
    p.feed(a, Input::NetworkChanged);
    let mut seen = Vec::new();
    let took = until_poked(&mut p, a, Duration::from_secs(2), &mut seen).expect("poked");
    assert!(sent(&p, INIT).len() > asleep, "case=the wake rekeys");
    let now = p.now();
    assert_ne!(
        p.core(a).unwrap().send_pair(now, &b_id),
        Some(before),
        "case=new session"
    );
    assert!(
        p.now() - start <= Duration::from_secs(2),
        "case=TTR {took:?}"
    );
}

/// S7: an interface switch makes every send fail for a moment. A send error is loss: no
/// `REGISTER` storm, no stall, and the OS event after it pokes.
#[test]
fn s7_send_error_storm() {
    let (mut p, a, _) = up();
    let before = registers(&p, a);
    fail_sends(&mut p, a, FailKind::Unreachable);
    p.run_for(Duration::from_millis(40));
    p.clear_filter();
    assert!(registers(&p, a) - before <= 2, "case=no REGISTER storm");
    p.feed(a, Input::NetworkChanged);
    let mut seen = statuses(&mut p, a);
    assert!(until_poked(&mut p, a, Duration::from_secs(2), &mut seen).is_some());
    p.run_for(Duration::from_secs(3));
    seen.extend(statuses(&mut p, a));
    assert!(!stalled(&seen), "case=never stalled: {seen:?}");
}

/// S10: upstream loss with the interface up. `a` stalls once, retries its `REGISTER` at
/// most `REGISTER_RETRY` apart, and heals within `REGISTER_RETRY` plus a tick once the
/// loss ends.
#[test]
fn s10_upstream_loss() {
    let (mut p, a, _) = up();
    let a_addr = p.addr(a).unwrap();
    p.set_filter(move |f| {
        if f.from == a_addr {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    p.run_for(Duration::from_secs(20));
    let mut gaps: Vec<Duration> = p
        .log()
        .iter()
        .filter(|f| f.from == a_addr && matches!(decode(&f.bytes), Ok(RelayMsg::Register { .. })))
        .map(|f| f.at)
        .collect();
    gaps.dedup();
    let late = gaps
        .windows(2)
        .rev()
        .take(3)
        .all(|w| w[1] - w[0] <= REGISTER_RETRY + TICK);
    assert!(late, "case=retries capped: {gaps:?}");
    let stalls = statuses(&mut p, a)
        .iter()
        .filter(|(s, _)| !s.healthy())
        .count();
    assert_eq!(stalls, 1, "case=stalled once");
    p.clear_filter();
    let took = until_poked(&mut p, a, REGISTER_RETRY + TICK * 2, &mut Vec::new()).expect("healed");
    assert!(took <= REGISTER_RETRY + TICK * 2, "case=TTR {took:?}");
}

/// S12: an OS network change while `a` reaches `b` still ends in a session.
#[test]
fn s12_change_while_connecting() {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let b = p.add_node(2, Some(r));
    let a = p.add_node(1, Some(r));
    p.run_for(Duration::from_secs(1));
    let (relay, _) = p.relay(r).unwrap();
    p.command(
        a,
        CallId::new(9),
        LinkCall::Reach {
            node: p.id(b).unwrap(),
            addr: relay,
            pin: None,
        },
    );
    p.run_for(Duration::from_millis(5));
    p.feed(a, Input::NetworkChanged);
    p.run_for(Duration::from_secs(2));
    let reached = p.outputs(a).into_iter().any(|o| {
        matches!(
            o,
            LinkOutput::Reply {
                reply: LinkReply::Reached(Ok(_)),
                ..
            }
        )
    });
    assert!(reached, "case=reached after the change");
}

/// One generated event of the determinism property.
#[derive(Debug, Clone, Copy)]
enum Ev {
    Changed(bool),
    Loss(bool),
    Skew(i64),
}

fn ev() -> impl Strategy<Value = Ev> {
    prop_oneof![
        any::<bool>().prop_map(Ev::Changed),
        any::<bool>().prop_map(Ev::Loss),
        (-10_000i64..700_000).prop_map(Ev::Skew),
    ]
}

/// The full trace of one run of `events`: every datagram and every output.
fn trace(events: &[(u16, Ev)]) -> (Vec<String>, Vec<String>) {
    let (mut p, _, a, b) = relay_pair();
    let mut outs = Vec::new();
    for (dt, e) in events {
        p.run_for(Duration::from_millis(u64::from(*dt)));
        match *e {
            Ev::Changed(on_a) => p.feed(if on_a { a } else { b }, Input::NetworkChanged),
            Ev::Loss(true) => p.set_filter(|_| Fate::Drop),
            Ev::Loss(false) => p.clear_filter(),
            Ev::Skew(ms) => p.skew_wall(ms),
        }
        for i in [a, b] {
            outs.extend(p.outputs(i).iter().map(|o| format!("{i} {o:?}")));
        }
    }
    let log = p.log().iter().map(|f| format!("{f:?}")).collect();
    (log, outs)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    /// 10-netcore.md invariant 12: the same events in the same order give the same
    /// datagrams and outputs (seeded entropy, injected clocks).
    #[test]
    fn the_same_events_give_the_same_actions(
        events in proptest::collection::vec((0u16..3_000, ev()), 1..20),
    ) {
        prop_assert_eq!(trace(&events), trace(&events));
    }
}
