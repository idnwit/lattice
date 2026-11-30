//! Contract: relay id pins of the dial rule, kept by the node or given by the host
//! (specs/02-connectivity.md, rules 19a, 21 and 21a; D54). Pins are keyed by the contact's
//! `host:port`, never by the address it resolved to.

#![allow(
    clippy::unwrap_used,
    reason = "test harness helpers: a failure should abort the test"
)]

mod support;

use lattice_quic::{QuicConfig, QuicTransport, RelayPin};
use lattice_transport::TransportError;
use std::net::SocketAddr;
use support::{bind, key, ping, serve_echo_all, spawn_cookie_only, spawn_relay};

/// A relay-mode worker at relay `seed`, echoing every dial.
async fn worker_at(seed: u8) -> (lattice_transport::HomeRelay, lattice_key::NodeId) {
    let relay = spawn_relay(seed).await;
    let worker = QuicTransport::bind(QuicConfig::new(key(1), relay, bind()))
        .await
        .unwrap();
    let id = lattice_transport::Transport::local_id(&worker);
    serve_echo_all(worker);
    (relay, id)
}

async fn deck() -> QuicTransport {
    QuicTransport::bind(QuicConfig::direct(key(2), bind()).unwrap())
        .await
        .unwrap()
}

/// A direct-only node with the worker's key, echoing every dial.
async fn direct_worker() -> SocketAddr {
    let w = QuicTransport::bind(QuicConfig::direct(key(1), bind()).unwrap())
        .await
        .unwrap();
    let at = w.local_addr().unwrap();
    serve_echo_all(w);
    at
}

/// Rule 21: a second dial of the same `host:port` uses the pin the first one learned.
#[tokio::test]
async fn a_second_dial_reuses_the_kept_pin() {
    let (relay, worker) = worker_at(130).await;
    let deck = deck().await;
    let first = deck
        .dial_at(worker, relay.addr(), RelayPin::Kept("w.example:7400"))
        .await
        .unwrap();
    assert_eq!(first.learned(), relay.relay_id());
    ping(&first.into_conn()).await;
    let second = deck
        .dial_at(worker, relay.addr(), RelayPin::Kept("w.example:7400"))
        .await
        .unwrap();
    assert_eq!(second.learned(), None, "pinned: nothing new to learn");
    ping(&second.into_conn()).await;
}

/// Rule 19a step 7, rule 21a: the node itself answered at that `host:port`: its kept pin
/// goes, whatever address the name resolves to now.
#[tokio::test]
async fn a_direct_win_clears_the_kept_pin() {
    let (relay, worker) = worker_at(131).await;
    let deck = deck().await;
    let host = RelayPin::Kept("w.example:7400");
    let learned = deck.dial_at(worker, relay.addr(), host).await.unwrap();
    assert_eq!(learned.learned(), relay.relay_id());
    let direct = direct_worker().await;
    let won = deck.dial_at(worker, direct, host).await.unwrap();
    assert_eq!(won.path(), lattice_transport::PathKind::Direct);
    let again = deck.dial_at(worker, relay.addr(), host).await.unwrap();
    assert_eq!(
        again.learned(),
        relay.relay_id(),
        "the pin was cleared: first contact again"
    );
}

/// Rule 21a, Relay invariant 10: a dial whose relay leg never registers keeps no pin.
#[tokio::test]
async fn a_failed_dial_keeps_no_pin() {
    let forged = spawn_cookie_only(key(50).node_id(), false).await;
    let deck = deck().await;
    let host = RelayPin::Kept("f.example:7400");
    let got = deck.dial_at(key(1).node_id(), forged, host).await;
    assert_eq!(got.map(drop), Err(TransportError::Unreachable));
    let (relay, worker) = worker_at(132).await;
    let real = deck.dial_at(worker, relay.addr(), host).await.unwrap();
    assert_eq!(
        real.learned(),
        relay.relay_id(),
        "the forged id was never pinned"
    );
}

/// Rule 21: the pin follows the `host:port`. After a DNS change to another relay, the kept
/// pin refuses it instead of pinning it on first contact.
#[tokio::test]
async fn a_pin_follows_the_host_not_the_address() {
    let (relay, worker) = worker_at(133).await;
    let (other, _) = worker_at(134).await;
    let deck = deck().await;
    let host = RelayPin::Kept("w.example:7400");
    deck.dial_at(worker, relay.addr(), host).await.unwrap();
    let moved = deck.dial_at(worker, other.addr(), host).await;
    assert_eq!(moved.map(drop), Err(TransportError::RelayIdMismatch));
}

/// A host that owns its pins (the deck's `deck/settings.toml`) decides alone: a given
/// `None` is first contact, whatever the node learned for another dial.
#[tokio::test]
async fn a_given_pin_bypasses_the_kept_one() {
    let (relay, worker) = worker_at(135).await;
    let deck = deck().await;
    deck.dial_at(worker, relay.addr(), RelayPin::Kept("w.example:7400"))
        .await
        .unwrap();
    let own = deck
        .dial_at(worker, relay.addr(), RelayPin::Given(None))
        .await
        .unwrap();
    assert_eq!(own.learned(), relay.relay_id(), "first contact again");
}
