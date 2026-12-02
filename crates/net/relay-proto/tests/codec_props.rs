//! Relay codec properties (01-transport.md, Relay invariants 1 and 3), and the peer
//! control codec (13-path-control.md › Wire).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test harness helpers: a failure should abort the test"
)]

use lattice_key::{NodeId, NodeKey, SecretKeyBytes, Signature};
use lattice_relay_proto::{
    Candidates, MAX_CANDIDATES, ObservedAddr, PeerMsg, RelayMsg, SignedCandidates, Token, decode,
    encode,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use std::net::{IpAddr, SocketAddr};

fn config() -> Config {
    Config {
        cases: 2048,
        rng_seed: RngSeed::Fixed(0x2e1a_7000),
        ..Config::default()
    }
}

fn node_id() -> impl Strategy<Value = NodeId> {
    any::<[u8; 32]>().prop_map(|s| NodeKey::from_secret(SecretKeyBytes::new(s)).node_id())
}

fn token() -> impl Strategy<Value = Token> {
    any::<[u8; 8]>().prop_map(Token::from_bytes)
}

fn addr() -> impl Strategy<Value = ObservedAddr> {
    (any::<IpAddr>(), any::<u16>())
        .prop_map(|(ip, port)| ObservedAddr::new(SocketAddr::new(ip, port)))
}

/// Owned form of a message, so the strategy can hold the tail bytes.
#[derive(Debug, Clone)]
enum Owned {
    Register(NodeId, [u8; 16], u64, [u8; 64], [u8; 16]),
    Cookie([u8; 16], [u8; 16], Option<NodeId>),
    RegOk(Token, ObservedAddr, u16, [u8; 16]),
    Keepalive(Token),
    Pong(ObservedAddr),
    Send(Token, NodeId, Vec<u8>),
    Recv(NodeId, Vec<u8>),
}

impl Owned {
    fn msg(&self) -> RelayMsg<'_> {
        match self {
            Self::Register(node_id, nonce, ts, sig, cookie) => RelayMsg::Register {
                node_id: *node_id,
                nonce: *nonce,
                ts: *ts,
                sig: Signature::from_bytes(*sig),
                cookie: *cookie,
            },
            Self::Cookie(cookie, nonce, relay_id) => RelayMsg::Cookie {
                cookie: *cookie,
                nonce: *nonce,
                relay_id: *relay_id,
            },
            Self::RegOk(token, observed, ttl, nonce) => RelayMsg::RegOk {
                token: *token,
                observed: *observed,
                ttl: *ttl,
                nonce: *nonce,
            },
            Self::Keepalive(token) => RelayMsg::Keepalive { token: *token },
            Self::Pong(observed) => RelayMsg::Pong {
                observed: *observed,
            },
            Self::Send(token, dst, packet) => RelayMsg::Send {
                token: *token,
                dst: *dst,
                packet,
            },
            Self::Recv(src, packet) => RelayMsg::Recv { src: *src, packet },
        }
    }
}

fn message() -> impl Strategy<Value = Owned> {
    let tail = || proptest::collection::vec(any::<u8>(), 0..1500);
    prop_oneof![
        (
            node_id(),
            any::<[u8; 16]>(),
            any::<u64>(),
            any::<[u8; 64]>(),
            any::<[u8; 16]>()
        )
            .prop_map(|(n, nonce, ts, sig, c)| Owned::Register(n, nonce, ts, sig, c)),
        // With and without `relay_id` (Relay invariant 11).
        (
            any::<[u8; 16]>(),
            any::<[u8; 16]>(),
            proptest::option::of(node_id())
        )
            .prop_map(|(c, n, id)| Owned::Cookie(c, n, id)),
        (token(), addr(), any::<u16>(), any::<[u8; 16]>())
            .prop_map(|(t, a, ttl, n)| Owned::RegOk(t, a, ttl, n)),
        token().prop_map(Owned::Keepalive),
        addr().prop_map(Owned::Pong),
        (token(), node_id(), tail()).prop_map(|(t, n, p)| Owned::Send(t, n, p)),
        (node_id(), tail()).prop_map(|(n, p)| Owned::Recv(n, p)),
    ]
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn every_message_roundtrips(m in message()) {
        let msg = m.msg();
        let mut wire = Vec::new();
        encode(&msg, &mut wire);
        prop_assert_eq!(decode(&wire), Ok(msg));
    }

    #[test]
    fn decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        drop(decode(&bytes));
    }

    #[test]
    fn decode_never_panics_on_truncated_messages(m in message(), cut in any::<prop::sample::Index>()) {
        let mut wire = Vec::new();
        encode(&m.msg(), &mut wire);
        drop(decode(&wire[..cut.index(wire.len() + 1)]));
    }

    #[test]
    fn every_peer_message_roundtrips(t in any::<u64>(), pong in any::<bool>()) {
        let m = if pong { PeerMsg::Pong(t) } else { PeerMsg::Ping(t) };
        prop_assert_eq!(PeerMsg::decode(&m.encode()), Some(m));
    }

    #[test]
    fn peer_decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..32)) {
        std::hint::black_box(PeerMsg::decode(&bytes));
    }

    /// 13-path-control.md, invariant 9: every valid list roundtrips, and opens only under
    /// its signer for its receiver.
    #[test]
    fn every_candidates_message_roundtrips(
        addrs in proptest::collection::vec(addr(), 0..=MAX_CANDIDATES),
        seeds in any::<(u8, u8)>(),
        seq in any::<u64>(),
    ) {
        let addrs: Vec<SocketAddr> = addrs.into_iter().map(ObservedAddr::addr).collect();
        let list = Candidates::try_new(addrs.clone());
        // Rule 27 refuses an address that names no host.
        prop_assume!(list.is_some());
        let list = list.unwrap();
        prop_assert_eq!(list.addrs(), &addrs[..]);
        let key = |s: u8| NodeKey::from_secret(SecretKeyBytes::new([s; 32]));
        let (a, b) = (key(seeds.0), key(seeds.1.wrapping_add(1)));
        let m = SignedCandidates::sign(&a, b.node_id(), seq, list.clone());
        let mut wire = Vec::new();
        m.encode(&mut wire);
        prop_assert_eq!(wire.len(), 1 + 32 + 8 + 1 + 18 * addrs.len() + 64);
        let back = SignedCandidates::decode(&wire);
        prop_assert_eq!(back.as_ref(), Some(&m));
        prop_assert_eq!(m.seq(), seq);
        prop_assert_eq!(m.open(&a.node_id(), &b.node_id()), Some(&list));
        if a.node_id() != b.node_id() {
            prop_assert_eq!(m.open(&b.node_id(), &b.node_id()), None);
            prop_assert_eq!(m.open(&a.node_id(), &a.node_id()), None);
        }
    }

    /// 13-path-control.md, invariant 9: no panic on any bytes, a `0x32` first byte included.
    #[test]
    fn candidates_decode_never_panics(
        n in any::<u8>(),
        bytes in proptest::collection::vec(any::<u8>(), 0..300),
    ) {
        let mut wire = vec![0x32];
        wire.extend_from_slice(&[7; 41]);
        wire.push(n);
        wire.extend_from_slice(&bytes);
        std::hint::black_box(SignedCandidates::decode(&wire));
        std::hint::black_box(SignedCandidates::decode(&bytes));
    }
}
