//! Relay id pin (01-transport.md, Relay rules 24–28; Relay invariants 10 and 12) and relay
//! RTT (specs/02-connectivity.md, rule 26).

use super::*;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

/// The cookie and the signed relay id of a `REGISTER` built now, checked against `node(1)`.
fn register_now(c: &mut RelayClient, nonce: [u8; 16]) -> ([u8; 16], [u8; 32]) {
    let mut out = Vec::new();
    c.register(&node(1), nonce, 1, &mut out);
    let Ok(RelayMsg::Register {
        nonce: n,
        ts,
        sig,
        cookie,
        ..
    }) = crate::decode(&out)
    else {
        panic!("expected REGISTER");
    };
    for relay in [[0; 32], *id(0).as_bytes(), *id(5).as_bytes()] {
        let signed = crate::engine::register_signed(&relay, n, ts, cookie);
        if node(1).node_id().verify(&signed, &sig).is_ok() {
            return (cookie, relay);
        }
    }
    panic!("REGISTER signed over an unknown relay id");
}

/// Rule 25.
#[test]
fn a_client_without_an_id_sends_an_all_zero_cookie() {
    let mut c = RelayClient::new(None);
    assert_eq!(register_now(&mut c, [1; 16]), ([0; 16], [0; 32]));
    let stale = cookie_from(None, [9; 16], [2; 16]);
    assert_eq!(c.on_datagram(Duration::ZERO, &stale), None, "not our nonce");
    assert_eq!(register_now(&mut c, [3; 16]), ([0; 16], [0; 32]));
    assert_eq!(c.relay_id(), None);
}

/// Rule 26 and specs/02-connectivity.md rule 21: the first matching `COOKIE` pins its id.
#[test]
fn first_contact_pins_the_relay_id() {
    let mut c = RelayClient::new(None);
    register_now(&mut c, [1; 16]);
    let got = c.on_datagram(Duration::ZERO, &cookie_from(Some(id(5)), [9; 16], [1; 16]));
    assert_eq!(got, Some(ClientEvent::IdLearned { relay_id: id(5) }));
    assert_eq!(c.relay_id(), Some(id(5)));
    assert!(c.poll_register(Duration::ZERO), "due at once");
    assert_eq!(register_now(&mut c, [2; 16]), ([9; 16], *id(5).as_bytes()));
}

/// Relay invariant 10: the id is read only from a `COOKIE` whose nonce matches.
#[test]
fn a_stale_cookie_never_sets_the_pin() {
    let mut c = RelayClient::new(None);
    register_now(&mut c, [1; 16]);
    register_now(&mut c, [2; 16]);
    let stale = cookie_from(Some(id(5)), [9; 16], [1; 16]);
    assert_eq!(c.on_datagram(Duration::ZERO, &stale), None);
    assert_eq!(c.relay_id(), None);
    assert_eq!(register_now(&mut c, [3; 16]), ([0; 16], [0; 32]));
}

/// Rule 26, specs/02-connectivity.md rule 24: no id anywhere stops with `relay.no_id`.
#[test]
fn a_cookie_without_an_id_and_no_pin_is_refused() {
    let mut c = RelayClient::new(None);
    register_now(&mut c, [1; 16]);
    let got = c.on_datagram(Duration::ZERO, &cookie_from(None, [9; 16], [1; 16]));
    assert_eq!(got, Some(ClientEvent::Stopped(IdError::Missing)));
    assert_eq!(c.stopped(), Some(IdError::Missing));
    assert!(!c.poll_register(Duration::from_secs(60)), "never retries");
    assert_eq!(c.next_deadline(), None);
}

/// Rule 21: a relay from before rule 24 still serves a client that holds a pin.
#[test]
fn a_pinned_client_accepts_a_cookie_without_an_id() {
    let mut c = RelayClient::new(Some(id(0)));
    register_now(&mut c, [1; 16]);
    let got = c.on_datagram(Duration::ZERO, &cookie_from(None, [9; 16], [1; 16]));
    assert_eq!(got, Some(ClientEvent::RegisterDue));
    assert_eq!(register_now(&mut c, [2; 16]), ([9; 16], *id(0).as_bytes()));
}

/// Relay invariant 10, specs/02-connectivity.md rule 23: against the pin for a peer's relay,
/// a `COOKIE` with another id is a mismatch; the pin is kept and never replaced by it.
#[test]
fn a_peer_relay_cookie_against_the_pin_is_a_mismatch() {
    let mut c = RelayClient::new(Some(id(0)));
    register_now(&mut c, [1; 16]);
    let got = c.on_datagram(Duration::ZERO, &cookie_from(Some(id(5)), [9; 16], [1; 16]));
    assert_eq!(got, Some(ClientEvent::RegisterDue), "retry at once");
    assert_eq!(c.relay_id(), Some(id(0)));
    assert_eq!(c.id_mismatches(), 1);
    assert_eq!(
        register_now(&mut c, [2; 16]),
        ([0; 16], *id(0).as_bytes()),
        "the spoofed cookie is not kept"
    );
}

/// Relay invariant 12, rule 28: three attempts in a row, each answered only by another id,
/// stop the client; each mismatch makes the next `REGISTER` due at once.
#[test]
fn three_mismatched_attempts_report_id_changed() {
    let mut c = RelayClient::new(Some(id(0)));
    let t = Duration::from_millis(10);
    for attempt in 1..=ID_MISMATCH_LIMIT {
        assert!(c.poll_register(t), "case=attempt {attempt}: due at once");
        let nonce = [attempt; 16];
        register_now(&mut c, nonce);
        let got = c.on_datagram(t, &cookie_from(Some(id(5)), [9; 16], nonce));
        let want = if attempt < ID_MISMATCH_LIMIT {
            ClientEvent::RegisterDue
        } else {
            ClientEvent::Stopped(IdError::Mismatched)
        };
        assert_eq!(got, Some(want), "case=attempt {attempt}");
    }
    assert_eq!(c.stopped(), Some(IdError::Mismatched));
    assert!(!c.poll_register(t + REGISTER_RETRY));
    assert_eq!(c.wrap_send(id(9), &[0x40], &mut Vec::new()), None);
}

/// Rule 28: a `REG_OK` resets the mismatch count.
#[test]
fn a_reg_ok_resets_the_mismatch_count() {
    let mut c = RelayClient::new(Some(id(0)));
    register_now(&mut c, [1; 16]);
    c.on_datagram(Duration::ZERO, &cookie_from(Some(id(5)), [9; 16], [1; 16]));
    register_now(&mut c, [2; 16]);
    c.on_datagram(Duration::ZERO, &cookie_from(Some(id(5)), [9; 16], [2; 16]));
    assert_eq!(c.id_mismatches(), 2);
    register_now(&mut c, [3; 16]);
    c.on_datagram(Duration::ZERO, &reg_ok([3; 16], 1));
    assert_eq!(c.id_mismatches(), 0);
}

/// One step of the proptest below.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The last `REGISTER` gets a `COOKIE` with another id.
    Mismatch,
    /// The last `REGISTER` gets a `COOKIE` with the expected id.
    Match,
    /// The last `REGISTER` gets its `REG_OK`.
    RegOk,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![Just(Step::Mismatch), Just(Step::Match), Just(Step::RegOk)]
}

proptest! {
    #![proptest_config(Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(0x2e1a_7028),
        ..Config::default()
    })]

    /// Relay invariant 12. Oracle: a count of mismatches since the last `REG_OK`.
    #[test]
    fn a_single_mismatched_cookie_never_stops_registration(
        steps in proptest::collection::vec(step(), 1..24)
    ) {
        let mut c = RelayClient::new(Some(id(0)));
        let mut since_reg_ok = 0u8;
        for (i, s) in steps.iter().enumerate() {
            let nonce = [u8::try_from(i).unwrap(); 16];
            register_now(&mut c, nonce);
            let wire = match s {
                Step::Mismatch => cookie_from(Some(id(5)), [9; 16], nonce),
                Step::Match => cookie_from(Some(id(0)), [8; 16], nonce),
                Step::RegOk => reg_ok(nonce, 1),
            };
            c.on_datagram(Duration::ZERO, &wire);
            match s {
                Step::Mismatch => since_reg_ok = since_reg_ok.saturating_add(1),
                Step::RegOk => since_reg_ok = 0,
                Step::Match => {}
            }
            if since_reg_ok >= ID_MISMATCH_LIMIT {
                prop_assert_eq!(c.stopped(), Some(IdError::Mismatched));
                return Ok(());
            }
            prop_assert_eq!(c.stopped(), None, "step {}", i);
            prop_assert_eq!(c.relay_id(), Some(id(0)));
            if matches!(s, Step::Mismatch | Step::Match) {
                prop_assert!(c.poll_register(Duration::ZERO), "next REGISTER due at once");
            }
        }
    }
}

/// specs/02-connectivity.md, rule 26: RTT is `KEEPALIVE` to the next `PONG`; a `PONG` later
/// than 5 s gives no sample, and the latest sample stays.
#[test]
fn relay_rtt_is_keepalive_to_pong_within_five_seconds() {
    let mut c = RelayClient::new(Some(id(0)));
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    assert_eq!(c.rtt(), None);
    let mut out = Vec::new();
    let t = KEEPALIVE_INTERVAL;
    assert!(c.poll_keepalive(t, &mut out));
    c.on_datagram(t + Duration::from_millis(23), &pong(4000));
    assert_eq!(c.rtt(), Some(Duration::from_millis(23)));
    let t2 = t + KEEPALIVE_INTERVAL;
    assert!(c.poll_keepalive(t2, &mut out));
    c.on_datagram(t2 + Duration::from_millis(5001), &pong(4000));
    assert_eq!(c.rtt(), Some(Duration::from_millis(23)), "late: no sample");
    c.on_datagram(t2 + Duration::from_secs(6), &pong(4000));
    assert_eq!(
        c.rtt(),
        Some(Duration::from_millis(23)),
        "one PONG per KEEPALIVE"
    );
}
