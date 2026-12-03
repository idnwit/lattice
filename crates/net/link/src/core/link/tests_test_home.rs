//! The deck's relay test on `harness::Pipe` (specs/02-connectivity.md, rule 28;
//! 15-link.md › Handle).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::home::RELAY_TEST_TIMEOUT;
use super::tests::Pipe;
use super::*;
use crate::core::relay::{Registration, RelayError};
use crate::harness::Fate;
use lattice_key::{NodeKey, SecretKeyBytes};

const SEC: Duration = Duration::from_secs(1);
const MS: Duration = Duration::from_millis(1);
fn test_call() -> CallId {
    CallId::new(901)
}

/// Runs `TestHome` on node `i`: its answer within `wait`, `None` while it pends.
fn test_home(p: &mut Pipe, i: usize, wait: Duration) -> Option<Result<Duration, RelayTestError>> {
    p.command(i, test_call(), LinkCall::TestHome);
    let mut got = None;
    let step = 10 * MS;
    let mut waited = Duration::ZERO;
    loop {
        for o in p.outputs(i) {
            if let LinkOutput::Reply {
                call,
                reply: LinkReply::Tested(r),
            } = o
                && call == test_call()
            {
                got = Some(r);
            }
        }
        if got.is_some() || waited >= wait {
            return got;
        }
        p.run_for(step);
        waited += step;
    }
}

/// A node at relay 0, registered.
fn registered() -> (Pipe, usize, SocketAddr) {
    let mut p = Pipe::new();
    p.add_relay(50);
    let a = p.add_node(1, Some(0));
    p.run_for(SEC);
    let (relay, _) = p.relay(0).unwrap();
    (p, a, relay)
}

/// Rule 28: a registered home answers the `KEEPALIVE` sent at once; the RTT is its `PONG`'s.
#[test]
fn test_home_answers_the_pong_rtt() {
    let (mut p, a, relay) = registered();
    let from = p.addr(a).unwrap();
    let (before, start) = (p.log().len(), p.now());
    let got = test_home(&mut p, a, SEC);
    assert_eq!(got, Some(Ok(20 * MS)), "the pipe's round trip");
    let sent: Vec<_> = p.log()[before..]
        .iter()
        .filter(|f| f.from == from && f.to == relay)
        .collect();
    assert_eq!(sent.len(), 1, "one KEEPALIVE: {sent:?}");
    assert_eq!(
        sent[0].at,
        start + 10 * MS,
        "sent at once, arrives one delay later"
    );
}

/// Rule 28: an unregistered home gets a `REGISTER` at once; the RTT runs to its `REG_OK`.
#[test]
fn test_home_registers_when_unregistered() {
    let mut p = Pipe::new();
    p.add_relay(50);
    let a = p.add_node(1, None);
    let (relay, id) = p.relay(0).unwrap();
    // The relay stays silent until the test, so the home stays unregistered.
    p.set_filter(move |f| {
        if f.from == relay {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    super::tests_home::set_home(&mut p, a, Some(HomeRelay::new(relay, id)));
    p.run_for(3 * SEC);
    let status = p.core(a).unwrap().relay_statuses()[0];
    assert_eq!(status.registration(), Registration::Registering);
    p.clear_filter();
    let got = test_home(&mut p, a, SEC);
    // No cookie is held: `REGISTER`, `COOKIE`, `REGISTER`, `REG_OK`.
    assert_eq!(got, Some(Ok(40 * MS)), "from the start to the REG_OK");
    let status = p.core(a).unwrap().relay_statuses()[0];
    assert!(matches!(
        status.registration(),
        Registration::Registered { .. }
    ));
}

/// Rule 28: no answer within `RELAY_TEST_TIMEOUT` fails `relay.timeout`, on the core's
/// own timer.
#[test]
fn test_home_times_out_on_the_core_timer() {
    let (mut p, a, relay) = registered();
    p.set_filter(move |f| {
        if f.from == relay {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let start = p.now();
    p.command(a, test_call(), LinkCall::TestHome);
    let deadline = p.core(a).unwrap().deadline();
    assert_eq!(
        deadline,
        Some(start + RELAY_TEST_TIMEOUT),
        "the core's timer"
    );
    assert_eq!(test_home_pending(&mut p, a, RELAY_TEST_TIMEOUT - MS), None);
    let got = test_home_pending(&mut p, a, MS);
    assert_eq!(got, Some(Err(RelayTestError::Timeout)));
    assert_eq!(got.unwrap().unwrap_err().code(), "relay.timeout");
}

/// The answer to the pending test within `wait`, without a new call.
fn test_home_pending(
    p: &mut Pipe,
    i: usize,
    wait: Duration,
) -> Option<Result<Duration, RelayTestError>> {
    p.run_for(wait);
    p.outputs(i).into_iter().find_map(|o| match o {
        LinkOutput::Reply {
            call,
            reply: LinkReply::Tested(r),
        } if call == test_call() => Some(r),
        _ => None,
    })
}

/// Rule 28: relay `none` fails at once with `link.no_home`.
#[test]
fn test_home_without_a_home_fails_at_once() {
    let mut p = Pipe::new();
    let a = p.add_node(1, None);
    let got = test_home(&mut p, a, Duration::ZERO);
    assert_eq!(got, Some(Err(RelayTestError::NoHome)));
    assert_eq!(got.unwrap().unwrap_err().code(), "link.no_home");
}

/// Rule 28: a stopped home registration fails at once with its own code.
#[test]
fn test_home_on_a_stopped_registration_fails_at_once() {
    let mut p = Pipe::new();
    p.add_relay(50);
    let a = p.add_node(1, None);
    let (relay, _) = p.relay(0).unwrap();
    let other = NodeKey::from_secret(SecretKeyBytes::new([77; 32])).node_id();
    super::tests_home::set_home(&mut p, a, Some(HomeRelay::new(relay, other)));
    p.run_for(120 * SEC);
    let status = p.core(a).unwrap().relay_statuses()[0];
    assert_eq!(
        status.registration(),
        Registration::Failed(RelayError::IdChanged)
    );
    let got = test_home(&mut p, a, Duration::ZERO);
    assert_eq!(
        got,
        Some(Err(RelayTestError::Stopped(RelayError::IdChanged)))
    );
    assert_eq!(got.unwrap().unwrap_err().code(), "relay.id_changed");
}

/// Runs `SetHome(relay)` on node `i` during a pending test: the test's answer in the same
/// step, `None` while it still pends.
fn set_home_mid_test(
    p: &mut Pipe,
    i: usize,
    relay: Option<HomeRelay>,
) -> Option<Result<Duration, RelayTestError>> {
    p.command(i, test_call(), LinkCall::TestHome);
    assert_eq!(test_home_pending(p, i, 10 * MS), None, "the test pends");
    p.command(i, CallId::new(900), LinkCall::SetHome(relay));
    p.outputs(i).into_iter().find_map(|o| match o {
        LinkOutput::Reply {
            call,
            reply: LinkReply::Tested(r),
        } if call == test_call() => Some(r),
        _ => None,
    })
}

/// Rule 28: relay `none` set while a test pends fails it at once with `link.no_home`.
#[test]
fn test_home_pending_when_home_is_cleared_fails_no_home() {
    let (mut p, a, relay) = registered();
    p.set_filter(move |f| {
        if f.from == relay {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let got = set_home_mid_test(&mut p, a, None);
    assert_eq!(got, Some(Err(RelayTestError::NoHome)));
    assert_eq!(got.unwrap().unwrap_err().code(), "link.no_home");
}

/// Rule 28: a home moved to another relay while a test pends fails it at once with
/// `relay.timeout`: the tested relay can no longer answer, and the new home's `REG_OK`
/// never ends it.
#[test]
fn test_home_pending_when_home_moves_fails_timeout() {
    let (mut p, a, relay) = registered();
    p.add_relay(51);
    let (other, other_id) = p.relay(1).unwrap();
    p.set_filter(move |f| {
        if f.from == relay {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let got = set_home_mid_test(&mut p, a, Some(HomeRelay::new(other, other_id)));
    assert_eq!(got, Some(Err(RelayTestError::Timeout)));
    assert_eq!(got.unwrap().unwrap_err().code(), "relay.timeout");
    // The new home registers; no second answer comes for the ended test.
    assert_eq!(test_home_pending(&mut p, a, RELAY_TEST_TIMEOUT), None);
    let status = p.core(a).unwrap().relay_statuses()[0];
    assert!(matches!(
        status.registration(),
        Registration::Registered { .. }
    ));
}
