//! Round and wake invariants (10-netcore.md, invariants 3, 5, 6, 10, 11; rules 4, 9,
//! 13–15, 18).

use super::tests::*;
use super::*;
use lattice_relay_proto::{RelayMsg, Token, decode};

/// Invariant 6.
#[test]
fn a_reg_ok_from_an_earlier_register_is_ignored() {
    let mut s = Sim::linked(-1000);
    let first = Sim::last_nonce(&s.changed(0));
    let second = Sim::last_nonce(&s.tick(1000));
    assert_ne!(first, second);
    let late = s.from(1010, r(), &reg_ok(first, 4001, 7));
    assert!(late.actions.is_empty(), "no round end, no poke");
    assert!(s.core.relays.home().unwrap().round.is_some());
    let acts = s.from(1020, r(), &reg_ok(second, 4001, 8)).actions;
    assert_eq!(health(&acts), [(true, true)]);
}

#[test]
fn the_client_keeps_its_token_until_the_matching_reg_ok() {
    let mut s = Sim::linked(-1000);
    let token = |s: &Sim| {
        let mut out = Vec::new();
        s.core.wrap_send(worker(), &[0x40], &mut out)?;
        match decode(&out) {
            Ok(RelayMsg::Send { token, .. }) => Some(token),
            _ => None,
        }
    };
    let n = Sim::last_nonce(&s.changed(0));
    assert_eq!(
        token(&s),
        Some(Token::from_bytes([1; 8])),
        "old token in the round"
    );
    s.from(30, r(), &reg_ok(n, 4001, 9));
    assert_eq!(token(&s), Some(Token::from_bytes([9; 8])));
}

/// Invariant 10.
#[test]
fn repeated_send_failures_open_one_round() {
    let mut s = Sim::linked(-1000);
    let mut regs = 0;
    for ms in 0..30 {
        regs += registers(&s.failed(ms, r())).len();
    }
    assert_eq!(regs, 1);
    assert!(s.core.relays.home().unwrap().last_register.unwrap().failed);
}

/// Invariant 11.
#[test]
fn a_network_change_never_resumes_a_stopped_registration() {
    let mut s = Sim::new();
    let mut acts = s.tick(0);
    for attempt in 1..=i64::from(lattice_relay_proto::ID_MISMATCH_LIMIT) {
        let n = Sim::last_nonce(&acts);
        acts = s.from(attempt, r(), &cookie(Some(id(9)), n)).actions;
    }
    assert!(s.core.relays.home().unwrap().client.stopped().is_some());
    assert!(s.changed(10).is_empty());
    s.skew_ms = 60_000;
    assert!(s.tick(20).is_empty(), "nor a wake");
    assert_eq!(s.core.deadline(), None);
}

/// Invariant 3, rule 14: retries wait 1, 2, 4, 5, 5 s; a nonce-matched answer resets the
/// wait.
#[test]
fn round_retries_double_up_to_register_retry_and_reset_on_an_answer() {
    let mut s = Sim::linked(-1000);
    s.changed(0);
    let log = s.run(17_100, Net::Down);
    let acts: Vec<Action> = log.iter().map(|(_, a)| a.clone()).collect();
    let times: Vec<Duration> = log
        .iter()
        .filter(|(_, a)| !registers(std::slice::from_ref(a)).is_empty())
        .map(|(d, _)| *d)
        .collect();
    let want: Vec<Duration> = [1000, 3000, 7000, 12_000, 17_000].map(t).to_vec();
    assert_eq!(times, want);
    let n = Sim::last_nonce(&acts);
    s.from(17_050, r(), &cookie(Some(id(100)), n));
    assert_eq!(
        s.core.relays.home().unwrap().round.unwrap().retry_at,
        t(18_050),
        "reset to REGISTER_FAST"
    );
}

/// Invariant 5: a wall-clock jump on any event, or a late tick, is a network change.
#[test]
fn wake_marks_every_registration_suspect() {
    let mut s = Sim::linked(-1000);
    s.core.acquire(x(), id(101)).unwrap();
    s.tick(-900);
    s.skew_ms = 600_000;
    let regs = registers(&s.tick(-800));
    assert_eq!(regs.iter().filter(|g| g.0 == r()).count(), 1, "home");
    assert_eq!(regs.iter().filter(|g| g.0 == x()).count(), 1, "extra");
}

#[test]
fn a_wake_seen_on_a_recv_counts() {
    let mut s = Sim::linked(-1000);
    s.skew_ms = 10_000;
    let step = s.from(0, r(), &recv(worker()));
    assert!(step.packet.is_some());
    assert_eq!(registers(&step.actions).len(), 1);
}

#[test]
fn a_late_tick_is_a_wake() {
    let mut s = Sim::linked(-1000);
    s.tick(0);
    let due = s.core.deadline().unwrap();
    let late = due + WAKE_JUMP;
    let acts = s.at_time(late, Event::Tick).actions;
    assert_eq!(registers(&acts).len(), 1, "a suspended process woke");
    let mut s = Sim::linked(-1000);
    s.tick(0);
    let due = s.core.deadline().unwrap();
    let acts = s.at_time(due + WAKE_JUMP - Duration::from_millis(1), Event::Tick);
    assert!(
        registers(&acts.actions).is_empty(),
        "late, but not by WAKE_JUMP"
    );
}
