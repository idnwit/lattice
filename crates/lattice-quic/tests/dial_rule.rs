//! Contract: the dial rule (specs/02-connectivity.md, rule 19a; D54), the branches where a
//! leg wins. A relay probe and a direct QUIC Initial race; the first answer decides
//! (01-transport.md, Path invariant 7).

#![allow(
    clippy::unwrap_used,
    reason = "test harness helpers: a failure should abort the test"
)]

mod support;

use lattice_quic::{QuicConfig, QuicTransport, RelayPin};
use lattice_transport::{Conn, PathKind, Transport};
use std::time::{Duration, Instant};
use support::{bind, key, ping, registered, serve_echo, spawn_relay, spawn_relay_deaf};

/// Rule 19a step 2: the own home relay is dialed through the home registration. Only the
/// two transports' sockets ever reach the relay: no probe socket.
#[tokio::test]
async fn a_home_relay_is_dialed_without_a_race() {
    let (home, seen, _) = spawn_relay_deaf(122).await;
    let worker = QuicTransport::bind(QuicConfig::new(key(1), home, bind()))
        .await
        .unwrap();
    let (worker_id, worker_at) = (worker.local_id(), worker.local_addr().unwrap());
    serve_echo(worker);
    let deck = QuicTransport::bind(QuicConfig::new(key(2), home, bind()))
        .await
        .unwrap();
    let dialed = deck
        .dial_at(worker_id, home.addr(), RelayPin::Given(None))
        .await
        .unwrap();
    assert_eq!(dialed.learned(), None, "nothing new to pin");
    ping(&dialed.into_conn()).await;
    let deck_at = deck.local_addr().unwrap();
    let sources = seen.lock().unwrap().clone();
    assert!(
        sources.iter().all(|s| *s == deck_at || *s == worker_at),
        "sources={sources:?}"
    );
}

/// Rule 19a steps 4 and 6, rule 21: a relay's `COOKIE` wins; the dialer registers there
/// and returns the id for the pin.
#[tokio::test]
async fn a_peer_relay_dial_pins_on_first_contact() {
    let relay = spawn_relay(120).await;
    let worker = QuicTransport::bind(QuicConfig::new(key(1), relay, bind()))
        .await
        .unwrap();
    let worker_id = worker.local_id();
    serve_echo(worker);
    let deck = QuicTransport::bind(QuicConfig::direct(key(2), bind()).unwrap())
        .await
        .unwrap();
    let dialed = deck
        .dial_at(worker_id, relay.addr(), RelayPin::Given(None))
        .await
        .unwrap();
    assert_eq!(
        dialed.learned(),
        relay.relay_id(),
        "pinned on first contact"
    );
    assert_eq!(dialed.path(), PathKind::Relay);
    let conn = dialed.into_conn();
    assert_eq!(conn.path().kind(), PathKind::Relay);
    ping(&conn).await;
}

/// Rule 19a step 4: a node answers the QUIC Initial; the dial waits for no probe. A
/// relay-mode dialer reaches a direct-only node through a separate transport.
#[tokio::test]
async fn a_direct_node_wins_the_race_at_once() {
    let relay = spawn_relay(121).await;
    let worker = QuicTransport::bind(QuicConfig::direct(key(1), bind()).unwrap())
        .await
        .unwrap();
    let (worker_id, at) = (worker.local_id(), worker.local_addr().unwrap());
    serve_echo(worker);
    let deck = QuicTransport::bind(QuicConfig::new(key(2), relay, bind()))
        .await
        .unwrap();
    let started = Instant::now();
    let dialed = deck
        .dial_at(worker_id, at, RelayPin::Given(None))
        .await
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "no probe wait: {:?}",
        started.elapsed()
    );
    assert_eq!(dialed.learned(), None);
    let conn = dialed.into_conn();
    assert_eq!(conn.path().kind(), PathKind::Direct);
    ping(&conn).await;
}

/// Rule 19a step 7, rule 21a: a pin for a node's `host:port` never blocks the direct dial,
/// and the dial reports a direct path, so the host drops that pin.
#[tokio::test]
async fn a_direct_win_ignores_a_relay_pin() {
    let worker = QuicTransport::bind(QuicConfig::direct(key(1), bind()).unwrap())
        .await
        .unwrap();
    let (worker_id, at) = (worker.local_id(), worker.local_addr().unwrap());
    serve_echo(worker);
    let deck = QuicTransport::bind(QuicConfig::direct(key(2), bind()).unwrap())
        .await
        .unwrap();
    let wrong = key(99).node_id();
    let dialed = tokio::time::timeout(
        Duration::from_secs(8),
        deck.dial_at(worker_id, at, RelayPin::Given(Some(wrong))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(dialed.path(), PathKind::Direct);
    assert_eq!(dialed.learned(), None);
    ping(&dialed.into_conn()).await;
}

/// Rule 19a step 9: a relay deaf to the first three probes answers the fourth (2.1 s after
/// the race starts) and still wins within `DIAL_BUDGET`.
#[tokio::test]
async fn a_relay_that_answers_a_later_probe_wins() {
    let (relay, _seen, deaf) = spawn_relay_deaf(124).await;
    let worker = QuicTransport::bind(QuicConfig::new(key(1), relay, bind()))
        .await
        .unwrap();
    registered(&worker).await;
    let worker_id = worker.local_id();
    serve_echo(worker);
    let deck = QuicTransport::bind(QuicConfig::direct(key(2), bind()).unwrap())
        .await
        .unwrap();
    *deaf.lock().unwrap() = Some(Instant::now() + Duration::from_millis(1500));
    let dialed = tokio::time::timeout(
        Duration::from_secs(8),
        deck.dial_at(worker_id, relay.addr(), RelayPin::Given(None)),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(dialed.learned(), relay.relay_id());
    ping(&dialed.into_conn()).await;
}
