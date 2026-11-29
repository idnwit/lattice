//! One test per recovery scenario (11-recovery-scenarios.md; 10-netcore.md, invariant 13).
//! Rows marked *(assumed)* there are fed as events here; the actions and state must match.

use super::tests::*;
use super::*;

/// The steps of a re-registration after `NetworkChanged` at 0 with the relay answering at
/// `rtt` ms: `COOKIE`, then `REG_OK`. Returns the `REG_OK`'s actions.
fn reregister(s: &mut Sim, start: i64, rtt: i64) -> Vec<Action> {
    let n = Sim::last_nonce(&s.changed(start));
    let acts = s.from(start + rtt, r(), &cookie(Some(id(100)), n)).actions;
    let regs = registers(&acts);
    assert_eq!(regs.len(), 1, "the REGISTER with the new cookie, at once");
    assert_eq!(regs[0].2, [9; 16]);
    s.from(start + 2 * rtt, r(), &reg_ok(regs[0].1, 4100, 5))
        .actions
}

#[test]
fn s1_wifi_switch() {
    let mut s = Sim::linked(-1000);
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(true, true)], "60 ms: round ended, poke");
    assert!(s.core.relays.home().unwrap().round.is_none());
    assert!(
        health(&s.from(120, r(), &recv(worker())).actions).is_empty(),
        "no stall"
    );
}

#[test]
fn s2_wifi_to_cellular() {
    let mut s = Sim::linked(-1000);
    let acts = reregister(&mut s, 0, 80);
    assert_eq!(health(&acts), [(true, true)], "160 ms");
}

#[test]
fn s3_nat_rebinding() {
    let mut s = Sim::linked(-1000);
    assert!(s.tick(0, &[worker()]).is_empty());
    let acts = s.tick(3000, &[]);
    assert_eq!(
        (health(&acts), keepalives(&acts)),
        (vec![(false, false)], vec![r()])
    );
    let n = Sim::last_nonce(&s.from(3030, r(), &pong(4001)).actions);
    let acts = s.from(3060, r(), &cookie(Some(id(100)), n)).actions;
    let n = Sim::last_nonce(&acts);
    assert_eq!(
        health(&s.from(3090, r(), &reg_ok(n, 4001, 6)).actions),
        [(false, true)]
    );
    assert_eq!(
        health(&s.from(3150, r(), &recv(worker())).actions),
        [(true, true)]
    );
}

/// The deck lost its network at −30000: every send fails. Returns at −1.
fn outage(s: &mut Sim) {
    s.tick(-30_000, &[worker()]);
    assert_eq!(registers(&s.changed(-30_000)).len(), 1);
    s.failed(-30_000, r());
    let log = s.run_until(-1, true);
    let stalled = log
        .iter()
        .any(|(d, a)| *d == t(-27_000) && matches!(a, Action::Status(st) if !st.healthy));
    assert!(stalled, "stalled at −27000");
    assert!(s.core.relays.home().unwrap().last_register.unwrap().failed);
}

#[test]
fn s4_short_outage() {
    let mut s = Sim::linked(-31_000);
    outage(&mut s);
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(false, true)], "60 ms: poke");
    assert_eq!(
        health(&s.from(120, r(), &recv(worker())).actions),
        [(true, true)]
    );
}

#[test]
fn s5_long_outage() {
    let mut s = Sim::linked(-31_000);
    outage(&mut s);
    // The idle timeout ended the connection: no peer left.
    s.core.forget(worker());
    let acts = reregister(&mut s, 0, 30);
    assert!(statuses(&acts).is_empty());
    assert!(
        s.core.relays.home().unwrap().client.is_registered(),
        "a dial may go at 60"
    );
}

#[test]
fn s6_sleep_wake() {
    let mut s = Sim::linked(-3000);
    s.skew_ms = 600_000;
    let acts = s.tick(-1500, &[]);
    assert_eq!(registers(&acts).len(), 1, "the wall clock jumped: a wake");
    s.failed(-1500, r());
    assert_eq!(s.core.deadline(), Some(t(-500)));
    assert_eq!(
        registers(&s.tick(-500, &[])).len(),
        1,
        "retry after REGISTER_FAST"
    );
    s.failed(-500, r());
    assert_eq!(s.core.deadline(), Some(t(1500)), "wait doubled to 2 s");
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts).iter().filter(|h| h.1).count(), 1, "poke");
}

#[test]
fn s7_send_error_storm() {
    let mut s = Sim::linked(-1000);
    assert_eq!(registers(&s.failed(-40, r())).len(), 1);
    assert!(s.failed(-40, r()).is_empty(), "that REGISTER failed");
    for _ in 0..30 {
        assert!(s.failed(-40, r()).is_empty(), "no new round");
    }
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(true, true)]);
}

#[test]
fn s8_relay_restart() {
    let mut s = Sim::linked(-1000);
    s.tick(0, &[worker()]);
    let acts = s.tick(3000, &[]);
    assert_eq!(
        (health(&acts), keepalives(&acts)),
        (vec![(false, false)], vec![r()])
    );
    assert_eq!(keepalives(&s.tick(4000, &[])), [r()], "probe 2");
    let n = Sim::last_nonce(&s.tick(5000, &[]));
    let acts = s.from(5030, r(), &cookie(Some(id(100)), n)).actions;
    let n = Sim::last_nonce(&acts);
    assert_eq!(
        health(&s.from(5060, r(), &reg_ok(n, 4000, 7)).actions),
        [(false, true)]
    );
    assert_eq!(
        health(&s.from(10_090, r(), &recv(worker())).actions),
        [(true, true)]
    );
}

#[test]
fn s10_upstream_loss() {
    let mut s = Sim::linked(-20_500);
    s.tick(-20_000, &[worker()]);
    let log = s.run_until(2001, false);
    let at = |pick: fn(&[Action]) -> usize| -> Vec<Duration> {
        log.iter()
            .filter(|(_, a)| pick(std::slice::from_ref(a)) > 0)
            .map(|(d, _)| *d)
            .collect()
    };
    let regs = at(|a| registers(a).len());
    let want = [-15_000, -14_000, -12_000, -8000, -3000, 2000]
        .map(t)
        .to_vec();
    assert_eq!(regs, want, "waits 1, 2, 4, 5, 5 s");
    let probes = at(|a| keepalives(a).len());
    assert_eq!(probes[..2], [-17_000, -16_000].map(t), "stall probes");
    let n = Sim::last_nonce(&log.iter().map(|(_, a)| a.clone()).collect::<Vec<_>>());
    let acts = s.from(2030, r(), &cookie(Some(id(100)), n)).actions;
    let n = Sim::last_nonce(&acts);
    assert_eq!(
        health(&s.from(2060, r(), &reg_ok(n, 4000, 8)).actions),
        [(false, true)]
    );
    assert_eq!(s.core.relays.home().unwrap().round, None, "wait reset");
    assert_eq!(
        health(&s.from(2120, r(), &recv(worker())).actions),
        [(true, true)]
    );
}

/// `NetCore`'s part; the busy sender is the harness test `a_busy_sender_recovers_on_the_peers_ack`.
#[test]
fn s11_busy_sender() {
    let mut s = Sim::linked(-30_500);
    s.tick(-30_000, &[worker()]);
    s.run_until(-1, false);
    let acts = reregister(&mut s, 0, 30);
    assert_eq!(health(&acts), [(false, true)], "the deck pings");
}

#[test]
fn s12_change_while_connecting() {
    let mut s = Sim::new();
    s.registered(-10_000);
    let acts = reregister(&mut s, 0, 30);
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
