//! Registrations on one node (01-transport.md, Path invariants 4–6; Relay invariant 10).

use super::tests::*;
use super::*;
use lattice_relay_proto::ID_MISMATCH_LIMIT;
use lattice_transport::{Registration, RelayError};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

/// Registers every registration with a `REG_OK` at `ms`.
fn register_all(s: &mut Sim, ms: i64) {
    for (to, n, _) in registers(&s.tick(ms, &[])) {
        s.from(ms, to, &reg_ok(n, 4000, 1));
    }
}

/// The relay a packet to `peer` goes through now.
fn via(s: &Sim, peer: NodeId) -> Option<SocketAddr> {
    s.core.wrap_send(peer, &[0x40], &mut Vec::new())
}

/// Path invariant 4.
#[test]
fn a_relay_datagram_from_an_unregistered_relay_is_dropped() {
    let mut s = Sim::new();
    let step = s.from(0, x(), &recv(id(2)));
    assert!(step.packet.is_none() && step.actions.is_empty());
    assert!(s.from(0, r(), &recv(id(2))).packet.is_some());
    s.core.acquire(x(), id(101)).unwrap();
    assert!(
        s.from(0, x(), &recv(id(2))).packet.is_some(),
        "registering there counts"
    );
}

/// Connect sequence step 3: the dialer registers at the target's relay, then sends there.
#[test]
fn a_dial_registers_at_the_target_relay_and_sends_there() {
    let mut s = Sim::new();
    s.core.acquire(x(), id(101)).unwrap();
    let regs = registers(&s.tick(0, &[]));
    let sent: Vec<_> = regs.iter().map(|g| g.0).collect();
    assert_eq!(sent, [r(), x()], "one REGISTER per relay");
    for (to, n, _) in regs {
        s.from(1, to, &reg_ok(n, 4000, 1));
    }
    s.core.route(t(1), id(2), x());
    assert_eq!(via(&s, id(2)), Some(x()));
    assert_eq!(via(&s, id(3)), Some(r()), "other peers: the home relay");
}

/// Direct-only mode: no home registration; a dial registers at the peer's relay only.
#[test]
fn a_direct_node_registers_only_at_a_dialed_relay() {
    let mut core = NetCore::new(Arc::new(key(2)), None, Nonces::seeded([1; 32]));
    assert_eq!(core.deadline(), None, "nothing to do");
    assert!(core.statuses().is_empty());
    core.acquire(x(), id(101)).unwrap();
    let acts = core.handle(t(0), 1, Event::Tick { sent: &[] }).actions;
    assert_eq!(
        registers(&acts).iter().map(|r| r.0).collect::<Vec<_>>(),
        [x()]
    );
}

proptest! {
    #![proptest_config(Config {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x2e1a_7006),
        ..Config::default()
    })]

    /// Path invariant 5. Oracle: the source of the last `RECV`.
    #[test]
    fn a_reply_goes_via_the_relay_of_the_last_recv(froms in proptest::collection::vec(any::<bool>(), 1..16)) {
        let mut s = Sim::new();
        s.core.acquire(x(), id(101)).unwrap();
        register_all(&mut s, 0);
        s.core.route(t(0), id(2), r());
        for from_x in froms {
            let relay = if from_x { x() } else { r() };
            s.from(1, relay, &recv(id(2)));
            prop_assert_eq!(via(&s, id(2)), Some(relay));
        }
    }
}

/// Relay invariant 10, specs/02-connectivity.md rule 23: a registration held at that relay
/// with another id refuses the dial at once, and no registration is added.
#[test]
fn a_held_registration_with_another_id_refuses_the_dial() {
    let mut s = Sim::new();
    assert_eq!(
        s.core.acquire(r(), id(9)),
        Err(RelayError::IdMismatch),
        "home pin"
    );
    s.core.acquire(x(), id(101)).unwrap();
    assert_eq!(
        s.core.acquire(x(), id(9)),
        Err(RelayError::IdMismatch),
        "extra"
    );
    let sent: Vec<_> = registers(&s.tick(0, &[])).iter().map(|r| r.0).collect();
    assert_eq!(sent, [r(), x()], "nothing for the refused dials");
    assert_eq!(s.core.acquire(r(), id(100)), Ok(()), "the same id dials");
}

/// Connect sequence step 7, Path invariant 6: an extra registration ends with its last use;
/// the home registration never ends.
#[test]
fn an_extra_registration_ends_with_its_last_release() {
    let mut s = Sim::new();
    s.core.acquire(x(), id(101)).unwrap();
    s.core.acquire(x(), id(101)).unwrap();
    register_all(&mut s, 0);
    s.core.route(t(0), id(2), x());
    s.core.release(x());
    assert!(s.core.relays.get(x()).is_some(), "one connection left");
    s.core.release(x());
    assert!(s.core.relays.get(x()).is_none());
    assert!(s.from(1, x(), &recv(id(2))).packet.is_none());
    assert_eq!(via(&s, id(2)), Some(r()), "the route fell back home");
    s.core.release(r());
    assert!(s.core.relays.get(r()).is_some(), "home never ends");
}

/// Relay rule 25: a re-pin clears the expected id and the cached cookie. Writing the pin
/// the client learned changes nothing (specs/10-settings.md, rule 39).
#[test]
fn a_repin_clears_the_cached_cookie() {
    let home = HomeRelay::unpinned(r());
    let core = NetCore::new(Arc::new(key(2)), Some(home), Nonces::seeded([1; 32]));
    let mut s = Sim {
        core,
        skew_ms: 0,
        now: Duration::ZERO,
    };
    let n = registers(&s.tick(0, &[]))[0].1;
    let acts = s.from(0, r(), &cookie(Some(id(100)), n)).actions;
    assert_eq!(registers(&acts)[0].2, [9; 16], "the cookie is used at once");
    assert!(
        !s.core.set_home(HomeRelay::new(r(), id(100))),
        "pin written"
    );
    assert_eq!(s.core.statuses()[0].relay_id(), Some(id(100)));
    assert!(s.core.set_home(HomeRelay::unpinned(r())), "re-pin");
    assert_eq!(s.core.statuses()[0].relay_id(), None);
    assert_eq!(registers(&s.tick(1, &[]))[0].2, [0; 16]);
}

/// specs/02-connectivity.md, rules 22–24: the code of a stop depends on whose id it was.
#[test]
fn id_errors_map_to_their_codes() {
    let mut s = Sim::new();
    s.core.acquire(x(), id(101)).unwrap();
    let mut acts = s.tick(0, &[]);
    for attempt in 1..=i64::from(ID_MISMATCH_LIMIT) {
        let mut next = Vec::new();
        for (to, n, _) in registers(&acts) {
            next.extend(s.from(attempt, to, &cookie(Some(id(9)), n)).actions);
        }
        acts = next;
    }
    let got: Vec<_> = s.core.statuses().iter().map(|s| s.registration()).collect();
    let want = [
        Registration::Failed(RelayError::IdChanged),
        Registration::Failed(RelayError::IdMismatch),
    ];
    assert_eq!(got, want);
    let home = HomeRelay::unpinned(r());
    let core = NetCore::new(Arc::new(key(2)), Some(home), Nonces::seeded([1; 32]));
    let mut s = Sim {
        core,
        skew_ms: 0,
        now: Duration::ZERO,
    };
    let n = registers(&s.tick(0, &[]))[0].1;
    s.from(0, r(), &cookie(None, n));
    assert_eq!(
        s.core.statuses()[0].registration(),
        Registration::Failed(RelayError::NoId)
    );
}
