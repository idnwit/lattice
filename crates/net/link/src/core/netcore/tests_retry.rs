//! Re-registration and wake invariants (10-netcore.md, invariants 2, 5, 6, 10, 11; rules 4,
//! 9, 13, 15, 18). The retry waits themselves: `lattice-relay-proto` `client::tests::retry`.

use super::tests::*;
use super::*;
use lattice_relay_proto::{RelayMsg, Token, decode};

/// Invariant 2, rule 13: a `REG_OK` for the `REGISTER` sent before the last network
/// change still counts; one for an older `REGISTER` does not.
#[test]
fn a_reg_ok_for_one_of_the_last_2_registers_counts() {
    for (name, back, counts) in [("the one before", 1, true), ("older", 2, false)] {
        let mut s = Sim::linked(-1000);
        let nonces: Vec<[u8; 16]> = (0..3)
            .map(|k| Sim::last_nonce(&s.changed(k * 10)))
            .collect();
        let acts = s.from(40, r(), &reg_ok(nonces[2 - back], 4001, 7)).actions;
        let want: &[(bool, bool)] = if counts { &[(true, true)] } else { &[] };
        assert_eq!(health(&acts), want, "case={name}: poke");
        // The newest `REGISTER` is still open either way (Relay rule 15).
        assert!(
            s.core.relays.home().unwrap().client.retrying(),
            "case={name}"
        );
    }
}

/// Invariant 6, rule 4.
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
    let old = Some(Token::from_bytes([1; 8]));
    assert_eq!(token(&s), old, "old token while suspect");
    s.from(30, r(), &reg_ok(n, 4001, 9));
    assert_eq!(token(&s), Some(Token::from_bytes([9; 8])));
}

/// Invariant 10, rule 18: an `unreachable` storm sends one `REGISTER`; the client's own
/// timer sends the next.
#[test]
fn repeated_send_failures_send_one_register() {
    let mut s = Sim::linked(-1000);
    let regs: usize = (0..30).map(|ms| registers(&s.failed(ms, r())).len()).sum();
    assert_eq!(regs, 1);
    assert!(s.core.relays.home().unwrap().client.retrying());
}

/// Invariant 11, rule 15.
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

/// Invariant 5, rule 9: a wall-clock jump of `WAKE_JUMP` or more on any event acts as a
/// network change, for every registration; a smaller one, or a late tick, does not.
#[test]
fn a_wall_clock_jump_on_any_event_is_a_wake() {
    let ms = |d: Duration| u64::try_from(d.as_millis()).expect("fits");
    let jump = ms(WAKE_JUMP);
    let cases = [
        ("tick, jump", jump, false, 2),
        ("recv, jump", jump, true, 2),
        ("tick, small jump", jump - 1, false, 0),
        ("tick, 10 s late", 0, false, 0),
    ];
    for (name, skew, on_recv, want) in cases {
        let mut s = Sim::linked(-1000);
        s.core.acquire(x(), id(101)).unwrap();
        let n = registers(&s.tick(-900))[0].1;
        s.from(-900, x(), &reg_ok(n, 4000, 2));
        s.skew_ms = skew;
        let at = if skew == 0 { 9_100 } else { -800 };
        let step = if on_recv {
            s.from(at, r(), &recv(worker()))
        } else {
            s.at(at, Event::Tick)
        };
        let to: Vec<_> = registers(&step.actions).iter().map(|g| g.0).collect();
        assert_eq!(to.len(), want, "case={name}: {to:?}");
        if on_recv {
            assert!(
                step.packet.is_some(),
                "case={name}: the packet still counts"
            );
        }
    }
}
