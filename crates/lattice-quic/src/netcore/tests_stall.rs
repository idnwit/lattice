//! Stall, probe and poke invariants (10-netcore.md, invariants 7–9; rules 5–7, 10, 11).

use super::tests::*;

/// Invariant 7.
#[test]
fn silence_with_unanswered_sends_stalls_after_three_seconds() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    assert_eq!(
        s.core.deadline(),
        Some(t(3000)),
        "the stall is the next deadline"
    );
    assert!(health(&s.tick(2999, &[])).is_empty());
    let acts = s.tick(3000, &[]);
    assert_eq!(health(&acts), [(false, false)]);
    assert_eq!(keepalives(&acts), [r()], "a probe at once");
}

#[test]
fn two_missed_keepalives_stall_an_idle_peer() {
    let mut s = Sim::linked(0);
    assert!(health(&s.tick(9_999, &[])).is_empty());
    assert_eq!(health(&s.tick(10_000, &[])), [(false, false)]);
}

#[test]
fn a_recv_heals_a_stalled_peer() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    s.tick(3000, &[]);
    let acts = s.from(3100, r(), &recv(worker())).actions;
    assert_eq!(health(&acts), [(true, true)], "healed and poked");
    assert_eq!(s.core.peers[&worker()].unanswered_since, None);
    assert!(health(&s.from(3200, r(), &recv(worker())).actions).is_empty());
}

/// An answer before `STALL_SILENCE` clears the unanswered send: no stall.
#[test]
fn an_answered_send_never_stalls() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    s.from(60, r(), &recv(worker()));
    assert!(health(&s.tick(3000, &[])).is_empty());
}

/// Invariant 8.
#[test]
fn a_stall_probe_finds_a_nat_rebinding() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    s.tick(3000, &[]);
    let acts = s.from(3030, r(), &pong(4001)).actions;
    assert_eq!(registers(&acts).len(), 1, "a rebind round");
    assert!(health(&acts).is_empty(), "a new address never pokes");
    assert_eq!(s.core.relays.home().unwrap().probe, None, "probes stopped");
}

#[test]
fn probes_stop_at_the_first_pong() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    s.tick(3000, &[]);
    let acts = s.from(3030, r(), &pong(4000)).actions;
    assert_eq!(health(&acts), [(false, true)], "the relay path works: poke");
    assert!(
        s.run_until(6000, false)
            .iter()
            .all(|(_, a)| keepalives(std::slice::from_ref(a)).is_empty())
    );
}

#[test]
fn two_unanswered_probes_reregister() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    assert_eq!(keepalives(&s.tick(3000, &[])), [r()]);
    assert_eq!(s.core.deadline(), Some(t(4000)));
    assert_eq!(keepalives(&s.tick(4000, &[])), [r()]);
    let acts = s.tick(5000, &[]);
    assert!(keepalives(&acts).is_empty());
    assert_eq!(registers(&acts).len(), 1, "a suspect round");
}

/// Invariant 9: a PONG with a new address never pokes, nor does its rebind's answer
/// before the round ends; the round's `REG_OK` does.
#[test]
fn a_pong_with_a_new_address_does_not_poke() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    s.tick(3000, &[]);
    let n = Sim::last_nonce(&s.from(3030, r(), &pong(4001)).actions);
    assert!(health(&s.from(3060, r(), &cookie(Some(id(100)), n)).actions).is_empty());
    let n = s.core.relays.home().unwrap().client.observed().map(|_| ());
    assert!(n.is_some(), "still registered on the old token");
}

/// Rule 6: a PONG outside a stall is a keepalive answer, no poke.
#[test]
fn a_pong_outside_a_stall_does_not_poke() {
    let mut s = Sim::linked(-1000);
    assert!(s.from(0, r(), &pong(4000)).actions.is_empty());
}

/// Rule 7: a `RECV` through another relay moves the route and says so, without a poke.
#[test]
fn a_recv_through_another_relay_moves_the_route() {
    let mut s = Sim::linked(-1000);
    s.core.acquire(x(), id(101)).unwrap();
    let n = registers(&s.tick(-900, &[]))[0].1;
    s.from(-900, x(), &reg_ok(n, 4000, 2));
    let acts = s.from(0, x(), &recv(worker())).actions;
    let st = statuses(&acts);
    assert_eq!(st.len(), 1);
    assert_eq!((st[0].via, st[0].healthy, st[0].poke), (x(), true, false));
}

/// A `RECV` from a peer no dial or connection routed tracks nothing: no stall, no probe,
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
    let log = s.run_until(30_000, false);
    assert!(
        log.iter()
            .all(|(_, a)| statuses(std::slice::from_ref(a)).is_empty())
    );
}
