//! Property tests of `NetCore` (10-netcore.md, invariants 3, 4, 9 and 12).

use super::tests::*;
use super::*;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

/// One generated event; answers name the last `REGISTER`'s nonce and the last
/// `PEER_PING`'s `t`.
#[derive(Debug, Clone, Copy)]
enum Ev {
    Tick,
    Changed,
    Failed,
    PongSame,
    PongNew,
    Recv,
    PeerPong,
    Cookie,
    RegOk,
}

fn ev() -> impl Strategy<Value = Ev> {
    prop_oneof![
        Just(Ev::Tick),
        Just(Ev::Changed),
        Just(Ev::Failed),
        Just(Ev::PongSame),
        Just(Ev::PongNew),
        Just(Ev::Recv),
        Just(Ev::PeerPong),
        Just(Ev::Cookie),
        Just(Ev::RegOk),
    ]
}

/// A run: each event after `dt` ms.
fn run() -> impl Strategy<Value = Vec<(u16, Ev)>> {
    proptest::collection::vec((0u16..4000, ev()), 1..60)
}

/// What answers name: the last `REGISTER` nonce, the relay's view of our port, the last
/// `PEER_PING`'s `t`; when the last `REGISTER` went out, and whether a `REG_OK` answered it.
#[derive(Debug, Default)]
struct Seen {
    nonce: [u8; 16],
    port: u16,
    ping: u64,
    registered_at: i64,
    answered: bool,
}

/// Feeds `e` at `ms`.
fn feed(s: &mut Sim, ms: i64, e: Ev, seen: &mut Seen) -> Vec<Action> {
    let acts = match e {
        Ev::Tick => s.tick(ms),
        Ev::Changed => s.changed(ms),
        Ev::Failed => s.failed(ms, r()),
        Ev::PongSame => s.from(ms, r(), &pong(seen.port)).actions,
        Ev::PongNew => {
            seen.port = seen.port.wrapping_add(1);
            s.from(ms, r(), &pong(seen.port)).actions
        }
        Ev::Recv => s.from(ms, r(), &recv(worker())).actions,
        Ev::PeerPong => {
            let msg = lattice_relay_proto::PeerMsg::Pong(seen.ping);
            s.from(ms, r(), &recv_peer(msg)).actions
        }
        Ev::Cookie => s.from(ms, r(), &cookie(Some(id(100)), seen.nonce)).actions,
        Ev::RegOk => s.from(ms, r(), &reg_ok(seen.nonce, seen.port, 3)).actions,
    };
    if matches!(e, Ev::RegOk) {
        seen.answered = true;
    }
    if let Some(n) = registers(&acts).last() {
        (seen.nonce, seen.registered_at, seen.answered) = (n.1, ms, false);
    }
    if let Some(p) = pings(&acts).last() {
        seen.ping = p.1;
    }
    acts
}

/// Where the home registration and the worker stand before an event.
#[derive(Debug, Clone, Copy)]
struct Before {
    /// The last `REGISTER` has no `REG_OK` yet.
    open: bool,
    stalled: bool,
}

fn before(s: &Sim, seen: &Seen) -> Before {
    Before {
        open: !seen.answered,
        stalled: s.core.peer_healthy(worker()) == Some(false),
    }
}

/// Invariant 9's oracle: may this event poke? One path: no switch.
fn may_poke(b: Before, e: Ev) -> bool {
    match e {
        Ev::RegOk => b.open,
        Ev::PeerPong => b.stalled,
        _ => false,
    }
}

/// A linked deck with the counters [`feed`] needs.
fn start() -> (Sim, Seen) {
    let seen = Seen {
        port: 4000,
        ..Seen::default()
    };
    (Sim::linked(-1000), seen)
}

/// A relay at `R` answering each `REGISTER` after `rtt`: a `COOKIE`, or with the cookie a
/// `REG_OK`. Runs from a network change at 0, with more changes every `flap` ms until
/// `until`; returns when the client accepted a `REG_OK`: it pokes the worker routed there
/// (rule 5). `known`: the cookie came before.
fn registers_within(rtt: u64, flap: Option<u64>, until: u64, known: bool) -> Option<u64> {
    let mut s = Sim::linked(-1000);
    if known {
        let n = Sim::last_nonce(&s.changed(-900));
        let n = Sim::last_nonce(&s.from(-890, r(), &cookie(Some(id(100)), n)).actions);
        s.from(-880, r(), &reg_ok(n, 4000, 4));
    }
    let mut due: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut acts = s.changed(0);
    let mut now = 0u64;
    let mut next_flap = flap;
    // A stuck deadline never ends the run: bound the steps.
    let mut steps = 0u32;
    while now < until {
        steps += 1;
        if steps > 200_000 {
            return None;
        }
        for (_, n, c) in registers(&acts) {
            let answer = if c == [9; 16] {
                reg_ok(n, 4000, 4)
            } else {
                cookie(Some(id(100)), n)
            };
            due.push((now + rtt, answer));
        }
        if health(&acts).iter().any(|h| h.1) {
            return Some(now);
        }
        // An overdue deadline fires now, as in the owner loop.
        let deadline = s
            .core
            .deadline()
            .map(|d| (d.as_millis() as u64).saturating_sub(1_000_000).max(now));
        let next_due = due.iter().map(|d| d.0).min();
        now = [deadline, next_due, next_flap]
            .into_iter()
            .flatten()
            .min()?;
        let ms = i64::try_from(now).ok()?;
        if let Some(i) = due.iter().position(|d| d.0 == now) {
            let (_, bytes) = due.swap_remove(i);
            acts = s.from(ms, r(), &bytes).actions;
        } else if next_flap == Some(now) {
            next_flap = flap.map(|f| now + f);
            acts = s.changed(ms);
        } else {
            acts = s.tick(ms);
        }
    }
    None
}

proptest! {
    #![proptest_config(Config {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x0e7c_0de5),
        ..Config::default()
    })]

    /// Invariant 3: while a registration retries, its next `REGISTER` is due at most
    /// `REGISTER_RETRY` after the last one.
    #[test]
    fn suspect_implies_register_within_its_wait(events in run()) {
        let (mut s, mut seen) = start();
        let mut ms = 0i64;
        for (dt, e) in events {
            ms += i64::from(dt);
            feed(&mut s, ms, e, &mut seen);
            if s.core.relays.home().expect("home").client.retrying() {
                let bound = t(seen.registered_at) + lattice_relay_proto::REGISTER_RETRY;
                prop_assert!(s.core.deadline() <= Some(bound), "{:?} > {bound:?}", s.core.deadline());
            }
        }
    }

    /// Invariant 3: relays answering in up to 3 s still register.
    #[test]
    fn slow_relays_still_register(rtt in 1u64..3000) {
        prop_assert!(registers_within(rtt, None, 60_000, false).is_some(), "rtt={rtt}");
    }

    /// Invariant 4: network changes more than one relay RTT apart still let a `REG_OK`
    /// count; once the cookie is known, more than half a relay RTT apart.
    #[test]
    fn flapping_networks_still_register(
        (rtt, flap) in (1u64..450).prop_flat_map(|rtt| (Just(rtt), rtt + 1..2000)),
        half in 1u64..2000,
    ) {
        let got = registers_within(rtt, Some(flap), 60_000, false);
        prop_assert!(got.is_some(), "rtt={rtt} flap={flap}");
        let flap = half.max(rtt / 2 + 1);
        let got = registers_within(rtt, Some(flap), 60_000, true);
        prop_assert!(got.is_some(), "known cookie: rtt={rtt} flap={flap}");
    }

    /// Invariant 12: the same events in the same order give the same actions.
    #[test]
    fn the_same_events_give_the_same_actions(events in run()) {
        let trace = |events: &[(u16, Ev)]| {
            let (mut s, mut seen) = start();
            let mut ms = 0i64;
            let mut out = Vec::new();
            for (dt, e) in events {
                ms += i64::from(*dt);
                out.push(feed(&mut s, ms, *e, &mut seen));
            }
            out
        };
        prop_assert_eq!(trace(&events), trace(&events));
    }

    /// Invariant 9: a poke comes exactly from an accepted `REG_OK`, or the first `PEER_PONG`
    /// after the path was dead. A relay `PONG` never pokes.
    #[test]
    fn a_poke_comes_only_from_a_reg_ok_or_a_heal(events in run()) {
        let (mut s, mut seen) = start();
        let mut ms = 0i64;
        for (dt, e) in events {
            ms += i64::from(dt);
            let b = before(&s, &seen);
            let acts = feed(&mut s, ms, e, &mut seen);
            let poked = health(&acts).iter().any(|h| h.1);
            prop_assert!(!poked || may_poke(b, e), "{e:?} poked from {b:?}");
            let healed = b.stalled && s.core.peer_healthy(worker()) == Some(true);
            prop_assert!(!healed || poked, "{e:?} healed without a poke");
        }
    }
}
