//! `relays` unit tests: several registrations on one socket (01-transport.md, Path
//! invariants 4–6; Relay invariant 10).

use super::*;
use lattice_key::SecretKeyBytes;
use lattice_relay_proto::{ID_MISMATCH_LIMIT, ObservedAddr, RelayMsg, Token, decode, encode};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

fn id(seed: u8) -> NodeId {
    key(seed).node_id()
}

fn at(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

const A: u16 = 7400;
const B: u16 = 7500;

fn wire(msg: &RelayMsg<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    encode(msg, &mut out);
    out
}

/// Runs the timers once; returns each `REGISTER` sent as (relay, nonce, cookie).
fn registers(r: &mut Relays, nonce: u8) -> Vec<(SocketAddr, [u8; 16], [u8; 16])> {
    let mut sends = Vec::new();
    r.drive(Duration::ZERO, &key(1), || Some([nonce; 16]), 1, &mut sends);
    sends
        .iter()
        .filter_map(|(to, bytes)| match decode(bytes) {
            Ok(RelayMsg::Register { nonce, cookie, .. }) => Some((*to, nonce, cookie)),
            _ => None,
        })
        .collect()
}

fn reg_ok(nonce: [u8; 16]) -> Vec<u8> {
    wire(&RelayMsg::RegOk {
        token: Token::from_bytes([1; 8]),
        observed: ObservedAddr::new(at(4000)),
        ttl: 90,
        nonce,
    })
}

fn cookie(relay_id: Option<NodeId>, nonce: [u8; 16]) -> Vec<u8> {
    wire(&RelayMsg::Cookie {
        cookie: [9; 16],
        nonce,
        relay_id,
    })
}

fn recv(src: NodeId) -> Vec<u8> {
    wire(&RelayMsg::Recv {
        src,
        packet: &[0x40],
    })
}

/// Registers every pending registration with a `REG_OK`.
fn register_all(r: &mut Relays, nonce: u8) {
    for (to, n, _) in registers(r, nonce) {
        r.on_datagram(Duration::ZERO, to, &reg_ok(n));
    }
}

/// The relay a packet to `peer` goes through now.
fn via(r: &Relays, peer: NodeId) -> Option<SocketAddr> {
    r.wrap_send(peer, &[0x40], &mut Vec::new())
}

/// Path invariant 4.
#[test]
fn a_relay_datagram_from_an_unregistered_relay_is_dropped() {
    let mut r = Relays::new(HomeRelay::new(at(A), id(100)));
    assert_eq!(r.on_datagram(Duration::ZERO, at(B), &recv(id(2))), None);
    let from_home = r.on_datagram(Duration::ZERO, at(A), &recv(id(2)));
    assert!(matches!(from_home, Some(ClientEvent::Packet { .. })));
    r.acquire(at(B), id(101)).unwrap();
    let from_extra = r.on_datagram(Duration::ZERO, at(B), &recv(id(2)));
    assert!(
        matches!(from_extra, Some(ClientEvent::Packet { .. })),
        "registering there counts"
    );
}

/// Connect sequence step 3: the dialer registers at the target's relay, then sends there.
#[test]
fn a_dial_registers_at_the_target_relay_and_sends_there() {
    let mut r = Relays::new(HomeRelay::new(at(A), id(100)));
    r.acquire(at(B), id(101)).unwrap();
    let sent: Vec<_> = registers(&mut r, 1).iter().map(|s| s.0).collect();
    assert_eq!(sent, [at(A), at(B)], "one REGISTER per relay");
    for (to, n) in [(at(A), [1; 16]), (at(B), [1; 16])] {
        r.on_datagram(Duration::ZERO, to, &reg_ok(n));
    }
    r.route(id(2), at(B));
    assert_eq!(via(&r, id(2)), Some(at(B)));
    assert_eq!(via(&r, id(3)), Some(at(A)), "other peers: the home relay");
}

proptest! {
    #![proptest_config(Config {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x2e1a_7006),
        ..Config::default()
    })]

    /// Path invariant 5. Oracle: the source of the last `RECV`.
    #[test]
    fn a_reply_goes_via_the_relay_of_the_last_recv(froms in proptest::collection::vec(any::<bool>(), 1..16)) {
        let mut r = Relays::new(HomeRelay::new(at(A), id(100)));
        r.acquire(at(B), id(101)).unwrap();
        register_all(&mut r, 1);
        for from_b in froms {
            let relay = if from_b { at(B) } else { at(A) };
            r.on_datagram(Duration::ZERO, relay, &recv(id(2)));
            prop_assert_eq!(via(&r, id(2)), Some(relay));
        }
    }
}

/// Relay invariant 10, specs/02-connectivity.md rule 23: a registration held at that relay
/// with another id refuses the dial at once, and no registration is added.
#[test]
fn a_held_registration_with_another_id_refuses_the_dial() {
    let mut r = Relays::new(HomeRelay::new(at(A), id(100)));
    assert_eq!(
        r.acquire(at(A), id(9)),
        Err(RelayError::IdMismatch),
        "home pin"
    );
    r.acquire(at(B), id(101)).unwrap();
    assert_eq!(
        r.acquire(at(B), id(9)),
        Err(RelayError::IdMismatch),
        "extra"
    );
    let sent: Vec<_> = registers(&mut r, 1).iter().map(|s| s.0).collect();
    assert_eq!(sent, [at(A), at(B)], "nothing for the refused dials");
    assert_eq!(r.acquire(at(A), id(100)), Ok(()), "the same id dials");
}

/// Connect sequence step 7, Path invariant 6: an extra registration ends with its last use;
/// the home registration never ends.
#[test]
fn an_extra_registration_ends_with_its_last_release() {
    let mut r = Relays::new(HomeRelay::new(at(A), id(100)));
    r.acquire(at(B), id(101)).unwrap();
    r.acquire(at(B), id(101)).unwrap();
    register_all(&mut r, 1);
    r.route(id(2), at(B));
    r.release(at(B));
    assert!(r.get(at(B)).is_some(), "one connection left");
    r.release(at(B));
    assert!(r.get(at(B)).is_none());
    assert_eq!(r.on_datagram(Duration::ZERO, at(B), &recv(id(2))), None);
    assert_eq!(via(&r, id(2)), Some(at(A)), "the route fell back home");
    r.release(at(A));
    assert!(r.get(at(A)).is_some(), "home never ends");
}

/// Relay rule 25: a re-pin clears the expected id and the cached cookie. Writing the pin
/// the client learned changes nothing (specs/10-settings.md, rule 39).
#[test]
fn a_repin_clears_the_cached_cookie() {
    let mut r = Relays::new(HomeRelay::unpinned(at(A)));
    let (_, n, _) = registers(&mut r, 1)[0];
    let learned = r.on_datagram(Duration::ZERO, at(A), &cookie(Some(id(100)), n));
    assert_eq!(learned, Some(ClientEvent::IdLearned { relay_id: id(100) }));
    assert_eq!(registers(&mut r, 2)[0].2, [9; 16], "the cookie is used");
    assert!(!r.set_home(HomeRelay::new(at(A), id(100))), "pin written");
    assert_eq!(r.home_status().relay_id(), Some(id(100)));
    assert!(r.set_home(HomeRelay::unpinned(at(A))), "re-pin");
    assert_eq!(r.home_status().relay_id(), None);
    assert_eq!(registers(&mut r, 3)[0].2, [0; 16]);
}

/// specs/02-connectivity.md, rules 22–24: the code of a stop depends on whose id it was.
#[test]
fn id_errors_map_to_their_codes() {
    let mut r = Relays::new(HomeRelay::new(at(A), id(100)));
    r.acquire(at(B), id(101)).unwrap();
    for attempt in 1..=ID_MISMATCH_LIMIT {
        for (to, n, _) in registers(&mut r, attempt) {
            r.on_datagram(Duration::ZERO, to, &cookie(Some(id(9)), n));
        }
    }
    let got: Vec<_> = r.statuses().iter().map(|s| s.registration()).collect();
    let want = [
        Registration::Failed(RelayError::IdChanged),
        Registration::Failed(RelayError::IdMismatch),
    ];
    assert_eq!(got, want);
    let mut unpinned = Relays::new(HomeRelay::unpinned(at(A)));
    let (_, n, _) = registers(&mut unpinned, 1)[0];
    unpinned.on_datagram(Duration::ZERO, at(A), &cookie(None, n));
    assert_eq!(
        unpinned.home_status().registration(),
        Registration::Failed(RelayError::NoId)
    );
}
