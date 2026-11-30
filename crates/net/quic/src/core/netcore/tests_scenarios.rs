//! One test per recovery scenario (11-recovery-scenarios.md; 10-netcore.md, invariant 13).
//! Rows marked *(assumed)* there are fed as events here; the actions and state must match.
//! The deck ticks at 500 + k·1000 ([`Sim::up`] from −3500).

use super::tests::*;
use super::*;

/// The steps of a re-registration after `NetworkChanged` at `start` with the relay
/// answering at `rtt` ms: `COOKIE`, then `REG_OK`. Returns the `REG_OK`'s actions.
fn reregister(s: &mut Sim, start: i64, rtt: i64) -> Vec<Action> {
    let acts = s.changed(start);
    assert_eq!(pings(&acts).len(), 1, "a PEER_PING at once (Path rule 18)");
    let n = Sim::last_nonce(&acts);
    let acts = s.from(start + rtt, r(), &cookie(Some(id(100)), n)).actions;
    let regs = registers(&acts);
    assert_eq!(regs.len(), 1, "the REGISTER with the new cookie, at once");
    assert_eq!(regs[0].2, [9; 16]);
    let acts = s
        .from(start + 2 * rtt, r(), &reg_ok(regs[0].1, 4100, 5))
        .actions;
    assert_eq!(pings(&acts).len(), 1, "a PEER_PING at once (Path rule 19)");
    acts
}

/// The relay path dies on the tick at 2500 and its re-registration answers at 2560: then the
/// `PEER_PONG` at 2620 heals (S3, S8).
fn dies_then_heals(s: &mut Sim) {
    assert!(health(&s.tick(500)).is_empty(), "last PEER_PING answered");
    assert!(health(&s.tick(1500)).is_empty(), "missed 1");
    let acts = s.tick(2500);
    assert_eq!(health(&acts), [(false, false)], "missed 2: stalled");
    let n = Sim::last_nonce(&acts);
    let acts = s.from(2530, r(), &cookie(Some(id(100)), n)).actions;
    let n = Sim::last_nonce(&acts);
    let acts = s.from(2560, r(), &reg_ok(n, 4001, 6)).actions;
    assert_eq!(health(&acts), [(false, true)], "round ended: poke");
    assert_eq!(health(&s.answer(2560, &acts)), [(true, true)], "up at 2620");
}

#[test]
fn s1_wifi_switch() {
    let mut s = Sim::up(-3500, 0);
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(true, true)], "60 ms: round ended, poke");
    assert!(s.core.relays.home().unwrap().round.is_none());
    assert!(health(&s.answer(60, &acts)).is_empty(), "no stall");
    assert!(health(&s.tick(500)).is_empty(), "no miss");
}

#[test]
fn s2_wifi_to_cellular() {
    let mut s = Sim::up(-3500, 0);
    let acts = reregister(&mut s, 0, 80);
    assert_eq!(health(&acts), [(true, true)], "160 ms");
}

#[test]
fn s3_nat_rebinding() {
    let mut s = Sim::up(-3500, 0);
    dies_then_heals(&mut s);
}

/// The deck lost its network at −30000 after its `PEER_PONG` at −30440: with `Net::Fail`
/// every send fails. Its relay path misses 2 pings, the network change's and the tick's at
/// −29500, and stalls at −28500. Returns at −1.
fn outage(s: &mut Sim, net: Net) {
    let acts = s.changed(-30_000);
    assert_eq!(registers(&acts).len(), 1);
    if net == Net::Fail {
        assert!(s.failed(-30_000, r()).is_empty(), "a send error is loss");
    }
    let log = s.run(-1, net);
    let stalls: Vec<Duration> = log
        .iter()
        .filter(|(_, a)| matches!(a, Action::Status(st) if !st.healthy))
        .map(|(d, _)| *d)
        .collect();
    assert_eq!(stalls, [t(-28_500)], "2 missed pings");
    assert_eq!(s.core.peer_healthy(worker()), Some(false));
}

#[test]
fn s4_short_outage() {
    let mut s = Sim::up(-33_500, -30_000);
    outage(&mut s, Net::Fail);
    assert!(s.core.relays.home().unwrap().last_register.unwrap().failed);
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(false, true)], "60 ms: poke");
    assert_eq!(health(&s.answer(60, &acts)), [(true, true)], "up at 120");
}

#[test]
fn s5_long_outage() {
    let mut s = Sim::up(-33_500, -30_000);
    outage(&mut s, Net::Fail);
    // The idle timeout ended the connection: no peer left.
    s.core.forget(worker());
    let acts = reregister_no_peer(&mut s);
    assert!(statuses(&acts).is_empty());
    assert!(
        s.core.relays.home().unwrap().client.is_registered(),
        "a dial may go at 60"
    );
}

/// [`reregister`] with no peer to ping.
fn reregister_no_peer(s: &mut Sim) -> Vec<Action> {
    let n = Sim::last_nonce(&s.changed(0));
    let n = Sim::last_nonce(&s.from(30, r(), &cookie(Some(id(100)), n)).actions);
    s.from(60, r(), &reg_ok(n, 4100, 5)).actions
}

#[test]
fn s6_sleep_wake() {
    let mut s = Sim::up(-4500, -1500);
    s.skew_ms = 600_000;
    let acts = s.tick(-1500);
    assert_eq!(registers(&acts).len(), 1, "the wall clock jumped: a wake");
    assert!(s.failed(-1500, r()).is_empty(), "a send error is loss");
    assert_eq!(s.core.deadline(), Some(t(-500)));
    let acts = s.tick(-500);
    assert_eq!(registers(&acts).len(), 1, "retry after REGISTER_FAST");
    assert!(health(&acts).is_empty(), "missed 1: the wake's ping");
    s.failed(-500, r());
    let round = s.core.relays.home().unwrap().round.unwrap();
    assert_eq!(round.retry_at, t(1500), "wait doubled to 2 s");
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(true, true)], "poke; never stalled");
}

#[test]
fn s7_send_error_storm() {
    let mut s = Sim::up(-3500, -40);
    let acts = s.failed(-40, r());
    assert_eq!(registers(&acts).len(), 1);
    assert!(statuses(&acts).is_empty(), "a send error is loss: no stall");
    assert!(s.failed(-40, r()).is_empty(), "that REGISTER failed");
    for _ in 0..30 {
        assert!(s.failed(-40, r()).is_empty(), "no new round");
    }
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(true, true)], "never stalled");
    assert!(health(&s.answer(60, &acts)).is_empty());
}

#[test]
fn s8_relay_restart() {
    let mut s = Sim::up(-3500, 0);
    dies_then_heals(&mut s);
}

#[test]
fn s10_upstream_loss() {
    let mut s = Sim::up(-23_500, -20_000);
    let log = s.run(501, Net::Down);
    let at = |pick: fn(&[Action]) -> usize| -> Vec<Duration> {
        log.iter()
            .filter(|(_, a)| pick(std::slice::from_ref(a)) > 0)
            .map(|(d, _)| *d)
            .collect()
    };
    let regs = at(|a| registers(a).len());
    let want = [-17_500, -16_500, -14_500, -10_500, -5500, -500].map(t);
    assert_eq!(
        regs, want,
        "dead at −17500; waits 1, 2, 4, 5, 5 s, on the tick"
    );
    let stalls = at(|a| health(a).len());
    assert_eq!(stalls, [t(-17_500)], "stalled once");
    let tick: Vec<Action> = log
        .iter()
        .filter(|(d, _)| *d == t(500))
        .map(|(_, a)| a.clone())
        .collect();
    assert_eq!(health(&s.answer(500, &tick)), [(true, true)], "up at 560");
    let n = Sim::last_nonce(&s.tick(4500));
    let n = Sim::last_nonce(&s.from(4530, r(), &cookie(Some(id(100)), n)).actions);
    let acts = s.from(4560, r(), &reg_ok(n, 4000, 8)).actions;
    assert_eq!(health(&acts), [(true, true)], "its REG_OK pokes");
    assert_eq!(
        s.core.relays.home().unwrap().round,
        None,
        "round ended, wait reset"
    );
}

/// `NetCore`'s part; the busy sender is the harness test `a_busy_sender_recovers_on_the_peers_ack`.
#[test]
fn s11_busy_sender() {
    let mut s = Sim::up(-33_500, -30_000);
    outage(&mut s, Net::Down);
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(false, true)], "the deck pings");
    assert_eq!(health(&s.answer(60, &acts)), [(true, true)], "up at 120");
}

#[test]
fn s12_change_while_connecting() {
    let mut s = Sim::new();
    s.registered(-10_000);
    let acts = reregister_no_peer(&mut s);
    assert!(statuses(&acts).is_empty(), "no peer yet");
    assert!(s.core.relays.home().unwrap().client.is_registered());
    s.core.route(t(60), worker(), r());
    let mut out = Vec::new();
    assert_eq!(
        s.core.wrap_send(worker(), &[0xc0], &mut out),
        Some(r()),
        "the Initial goes"
    );
}
