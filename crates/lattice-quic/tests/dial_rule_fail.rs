//! Contract: the dial rule (specs/02-connectivity.md, rule 19a; D54), the branches where no
//! leg wins (01-transport.md, Path invariant 7; Relay invariant 10).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test harness helpers: a failure should abort the test"
)]

mod support;

use lattice_quic::{DIAL_BUDGET, QuicConfig, QuicTransport, RelayPin};
use lattice_transport::TransportError;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use support::{bind, key, spawn_black_hole, spawn_cookie_only};

/// Dials `at` from a direct-only deck; bounded well past the budget.
async fn dial(at: SocketAddr) -> (Result<(), TransportError>, Duration) {
    let deck = QuicTransport::bind(QuicConfig::direct(key(2), bind()).unwrap())
        .await
        .unwrap();
    let started = Instant::now();
    let got = tokio::time::timeout(
        DIAL_BUDGET + Duration::from_secs(3),
        deck.dial_at(key(1).node_id(), at, RelayPin::Given(None)),
    )
    .await
    .expect("the dial ends within its budget");
    (got.map(drop), started.elapsed())
}

/// Rule 19a step 9: nothing answers either leg: `transport.unreachable` at the budget.
#[tokio::test]
async fn a_silent_address_fails_unreachable_at_the_budget() {
    let (got, took) = dial(spawn_black_hole().await).await;
    assert_eq!(got.map_err(|e| e.code()), Err("transport.unreachable"));
    assert!(took >= DIAL_BUDGET, "took={took:?}");
}

/// Rule 19a step 4: a `COOKIE` from another source than the probed `ip:port` is dropped,
/// so it never makes the address a relay.
#[tokio::test]
async fn a_cookie_from_another_address_is_dropped() {
    let at = spawn_cookie_only(key(50).node_id(), true).await;
    let (got, took) = dial(at).await;
    assert_eq!(got.map_err(|e| e.code()), Err("transport.unreachable"));
    assert!(
        took >= DIAL_BUDGET,
        "never treated as a relay: took={took:?}"
    );
}

/// Rule 21a, Relay invariant 10: a relay leg that never registers fails, so no id is
/// returned for a pin. A forged `COOKIE` costs this one dial.
#[tokio::test]
async fn a_failed_relay_dial_learns_no_pin() {
    let at = spawn_cookie_only(key(50).node_id(), false).await;
    let (got, _) = dial(at).await;
    assert_eq!(got.map_err(|e| e.code()), Err("transport.unreachable"));
}
