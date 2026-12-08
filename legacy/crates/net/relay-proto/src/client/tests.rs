//! `client` unit tests.

mod retry;
mod rtt;

use super::*;
use crate::codec::{RelayMsg, encode};
use lattice_key::SecretKeyBytes;
use std::net::SocketAddr;

fn id(seed: u8) -> NodeId {
    node(seed).node_id()
}

fn node(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

const NONCE: [u8; 16] = [7; 16];

fn reg_ok(nonce: [u8; 16], token: u8) -> Vec<u8> {
    let observed = ObservedAddr::new(SocketAddr::from(([203, 0, 113, 5], 4000)));
    let mut wire = Vec::new();
    encode(
        &RelayMsg::RegOk {
            token: Token::from_bytes([token; 8]),
            observed,
            ttl: 90,
            nonce,
        },
        &mut wire,
    );
    wire
}

fn pong(port: u16) -> Vec<u8> {
    let mut wire = Vec::new();
    let observed = ObservedAddr::new(SocketAddr::from(([203, 0, 113, 5], port)));
    encode(&RelayMsg::Pong { observed }, &mut wire);
    wire
}

/// A client that sent `REGISTER` with `nonce` at `now`.
fn sent(c: &mut RelayClient, nonce: [u8; 16]) {
    c.register(&node(1), nonce, 1, &mut Vec::new());
}

fn token_of(c: &RelayClient) -> Option<Token> {
    let mut out = Vec::new();
    c.wrap_send(id(9), &[0x40], &mut out)?;
    match crate::decode(&out) {
        Ok(RelayMsg::Send { token, .. }) => Some(token),
        _ => None,
    }
}

#[test]
fn keepalive_every_25_seconds_after_registration() {
    let mut c = RelayClient::new();
    assert!(!c.is_registered());
    sent(&mut c, NONCE);
    let Some(ClientEvent::Registered { observed }) =
        c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1))
    else {
        panic!("expected Registered");
    };
    assert_eq!(observed.addr(), SocketAddr::from(([203, 0, 113, 5], 4000)));
    assert!(c.is_registered());
    assert_eq!(c.next_deadline(), KEEPALIVE_INTERVAL);
    let mut out = Vec::new();
    assert!(!c.poll_keepalive(Duration::from_secs(24), &mut out));
    assert!(c.poll_keepalive(KEEPALIVE_INTERVAL, &mut out));
}

/// Relay rule 27 (D65): `sig` is the node key over `nonce || ts || cookie`. No relay id.
#[test]
fn register_signs_nonce_ts_and_cookie_with_the_node_key() {
    let node = node(1);
    let mut c = RelayClient::new();
    let mut out = Vec::new();
    c.register(&node, [1; 16], 42, &mut out);
    c.on_datagram(Duration::ZERO, &cookie_msg([9; 16], [1; 16]));
    out.clear();
    c.register(&node, [7; 16], 42, &mut out);
    let Ok(RelayMsg::Register {
        node_id,
        nonce,
        ts,
        sig,
        cookie,
    }) = crate::decode(&out)
    else {
        panic!("expected REGISTER");
    };
    let mut signed = nonce.to_vec();
    signed.extend_from_slice(&ts.to_be_bytes());
    signed.extend_from_slice(&cookie);
    assert_eq!((node_id, ts, cookie), (node.node_id(), 42, [9; 16]));
    assert_eq!(out.len(), 137);
    assert_eq!(node_id.verify(&signed, &sig), Ok(()));
    let mut with_prefix = [0; 32].to_vec();
    with_prefix.extend_from_slice(&signed);
    assert!(
        node_id.verify(&with_prefix, &sig).is_err(),
        "no relay id prefix"
    );
}

#[test]
fn send_needs_registration() {
    let mut c = RelayClient::new();
    let mut out = Vec::new();
    assert_eq!(c.wrap_send(id(1), &[0x40], &mut out), None);
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    assert_eq!(c.wrap_send(id(1), &[0x40], &mut out), Some(()));
    assert_eq!(out.len(), crate::SEND_HEADER_LEN + 1);
}

#[test]
fn a_reg_ok_without_a_register_is_ignored() {
    let mut c = RelayClient::new();
    assert_eq!(c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1)), None);
    assert!(!c.is_registered());
}

#[test]
fn client_reregisters_after_sixty_seconds_of_silence() {
    let mut c = RelayClient::new();
    assert!(c.poll_register(Duration::ZERO));
    assert!(!c.poll_register(Duration::from_millis(999)));
    assert!(c.poll_register(REGISTER_FAST));
    assert!(
        !c.poll_register(Duration::from_millis(2999)),
        "the wait doubled"
    );
    assert!(c.poll_register(REGISTER_RETRY));
    sent(&mut c, NONCE);
    c.on_datagram(REGISTER_RETRY, &reg_ok(NONCE, 1));
    assert!(!c.poll_register(REGISTER_RETRY));
    let silent_until = REGISTER_RETRY + SILENCE_LIMIT;
    assert_eq!(c.next_deadline(), REGISTER_RETRY + KEEPALIVE_INTERVAL);
    let mut out = Vec::new();
    assert!(c.poll_keepalive(REGISTER_RETRY + KEEPALIVE_INTERVAL, &mut out));
    assert!(c.is_registered());
    assert!(!c.poll_register(silent_until - Duration::from_secs(1)));
    assert!(c.poll_register(silent_until));
    assert!(!c.is_registered());
    assert_eq!(c.wrap_send(id(1), &[0x40], &mut out), None);
}

#[test]
fn pong_from_the_same_address_keeps_the_registration_alive() {
    let mut c = RelayClient::new();
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    assert_eq!(
        c.on_datagram(Duration::from_secs(50), &pong(4000)),
        Some(ClientEvent::Pong)
    );
    assert!(!c.poll_register(Duration::from_secs(100)));
    assert!(c.is_registered());
}

/// Rule 16.
#[test]
fn a_pong_with_a_new_address_reregisters_at_once() {
    let mut c = RelayClient::new();
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    let t30 = Duration::from_secs(30);
    let moved = c.on_datagram(t30, &pong(4001));
    assert!(matches!(moved, Some(ClientEvent::AddrChanged { .. })));
    assert!(c.next_deadline() <= t30, "register is due now");
    assert!(c.poll_register(t30));
    sent(&mut c, [8; 16]);
    c.on_datagram(t30, &reg_ok([8; 16], 2));
    assert_eq!(token_of(&c), Some(Token::from_bytes([2; 8])));
    assert!(!c.poll_register(t30));
}

#[test]
fn recv_yields_the_packet_range() {
    let mut c = RelayClient::new();
    let mut wire = Vec::new();
    encode(
        &RelayMsg::Recv {
            src: id(1),
            packet: &[0x40, 7, 8],
        },
        &mut wire,
    );
    let Some(ClientEvent::Packet { src, packet }) = c.on_datagram(Duration::ZERO, &wire) else {
        panic!("expected Packet");
    };
    assert_eq!((src, wire.get(packet)), (id(1), Some(&[0x40, 7, 8][..])));
}

/// A `COOKIE` (33 bytes, D65: no relay id).
fn cookie_msg(cookie: [u8; 16], nonce: [u8; 16]) -> Vec<u8> {
    let mut wire = Vec::new();
    encode(&RelayMsg::Cookie { cookie, nonce }, &mut wire);
    wire
}

fn cookie_in(register: &[u8]) -> Option<[u8; 16]> {
    match crate::decode(register) {
        Ok(RelayMsg::Register { cookie, .. }) => Some(cookie),
        _ => None,
    }
}

/// Rule 22.
#[test]
fn a_cookie_for_the_last_register_is_used_at_once() {
    let mut c = RelayClient::new();
    let mut out = Vec::new();
    assert!(c.poll_register(Duration::ZERO));
    c.register(&node(1), [1; 16], 1, &mut out);
    assert_eq!(cookie_in(&out), Some([0; 16]), "no cookie yet");
    let t = Duration::from_millis(40);
    assert_eq!(
        c.on_datagram(t, &cookie_msg([9; 16], [2; 16])),
        None,
        "not our nonce"
    );
    assert_eq!(
        c.on_datagram(t, &cookie_msg([9; 16], [1; 16])),
        Some(ClientEvent::RegisterDue)
    );
    assert_eq!(c.next_deadline(), t, "due now, not after the retry");
    assert!(c.poll_register(t));
    out.clear();
    c.register(&node(1), [2; 16], 1, &mut out);
    assert_eq!(cookie_in(&out), Some([9; 16]));
}

/// Rule 22, registered: a rebind's `REGISTER` gets a `COOKIE`; the next one is due at once,
/// not after [`REGISTER_RETRY`], and the token stays until its `REG_OK`.
#[test]
fn a_cookie_while_registered_reregisters_at_once() {
    let mut c = RelayClient::new();
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    let t = Duration::from_secs(30);
    c.on_datagram(t, &pong(4001));
    assert!(c.poll_register(t));
    let mut out = Vec::new();
    c.register(&node(1), [2; 16], 1, &mut out);
    let t1 = t + Duration::from_millis(40);
    assert_eq!(
        c.on_datagram(t1, &cookie_msg([9; 16], [2; 16])),
        Some(ClientEvent::RegisterDue)
    );
    assert!(c.next_deadline() <= t1, "due now, not after the retry");
    assert!(c.poll_register(t1));
    assert!(c.is_registered(), "the token stays");
    out.clear();
    c.register(&node(1), [3; 16], 1, &mut out);
    assert_eq!(cookie_in(&out), Some([9; 16]));
    c.on_datagram(t1, &reg_ok([3; 16], 2));
    assert_eq!(token_of(&c), Some(Token::from_bytes([2; 8])));
}

/// Rule 22: a duplicate `COOKIE` for a `REGISTER` already answered costs nothing.
#[test]
fn a_duplicate_cookie_is_ignored() {
    let mut c = RelayClient::new();
    let mut out = Vec::new();
    assert!(c.poll_register(Duration::ZERO));
    c.register(&node(1), [1; 16], 1, &mut out);
    let first = cookie_msg([9; 16], [1; 16]);
    assert_eq!(
        c.on_datagram(Duration::ZERO, &first),
        Some(ClientEvent::RegisterDue)
    );
    assert!(c.poll_register(Duration::ZERO));
    c.register(&node(1), [2; 16], 1, &mut out);
    let t = Duration::from_millis(40);
    assert_eq!(c.on_datagram(t, &first), None, "duplicate");
    assert!(!c.poll_register(t), "no extra REGISTER");
    out.clear();
    c.register(&node(1), [3; 16], 1, &mut out);
    assert_eq!(cookie_in(&out), Some([9; 16]), "the cookie is kept");
}
