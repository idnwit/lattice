//! `client` unit tests.

mod pin;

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
    let mut c = RelayClient::new(Some(id(0)));
    assert!(!c.is_registered());
    sent(&mut c, NONCE);
    let Some(ClientEvent::Registered { observed }) =
        c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1))
    else {
        panic!("expected Registered");
    };
    assert_eq!(observed.addr(), SocketAddr::from(([203, 0, 113, 5], 4000)));
    assert!(c.is_registered());
    assert_eq!(c.next_deadline(), Some(KEEPALIVE_INTERVAL));
    let mut out = Vec::new();
    assert!(!c.poll_keepalive(Duration::from_secs(24), &mut out));
    assert!(c.poll_keepalive(KEEPALIVE_INTERVAL, &mut out));
}

#[test]
fn register_signs_relay_id_nonce_ts_and_cookie() {
    let (relay, node) = (id(0), node(1));
    let mut c = RelayClient::new(Some(relay));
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
    let mut signed = relay.as_bytes().to_vec();
    signed.extend_from_slice(&nonce);
    signed.extend_from_slice(&ts.to_be_bytes());
    signed.extend_from_slice(&cookie);
    assert_eq!((node_id, ts, cookie), (node.node_id(), 42, [9; 16]));
    assert_eq!(node_id.verify(&signed, &sig), Ok(()));
}

#[test]
fn send_needs_registration() {
    let mut c = RelayClient::new(Some(id(0)));
    let mut out = Vec::new();
    assert_eq!(c.wrap_send(id(1), &[0x40], &mut out), None);
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    assert_eq!(c.wrap_send(id(1), &[0x40], &mut out), Some(()));
    assert_eq!(out.len(), crate::SEND_HEADER_LEN + 1);
}

/// Rule 15: two REGISTERs in flight; only the last one's REG_OK counts, in either order.
#[test]
fn only_the_reg_ok_of_the_last_register_is_accepted() {
    for late_first in [true, false] {
        let mut c = RelayClient::new(Some(id(0)));
        sent(&mut c, [1; 16]);
        sent(&mut c, [2; 16]);
        let (stale, live) = (reg_ok([1; 16], 1), reg_ok([2; 16], 2));
        let order = if late_first {
            [&stale, &live]
        } else {
            [&live, &stale]
        };
        for wire in order {
            c.on_datagram(Duration::ZERO, wire);
        }
        assert_eq!(
            token_of(&c),
            Some(Token::from_bytes([2; 8])),
            "case=late_first {late_first}"
        );
    }
}

#[test]
fn a_reg_ok_without_a_register_is_ignored() {
    let mut c = RelayClient::new(Some(id(0)));
    assert_eq!(c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1)), None);
    assert!(!c.is_registered());
}

#[test]
fn client_reregisters_after_sixty_seconds_of_silence() {
    let mut c = RelayClient::new(Some(id(0)));
    assert!(c.poll_register(Duration::ZERO));
    assert!(!c.poll_register(Duration::from_secs(4)));
    assert!(c.poll_register(REGISTER_RETRY));
    sent(&mut c, NONCE);
    c.on_datagram(REGISTER_RETRY, &reg_ok(NONCE, 1));
    assert!(!c.poll_register(REGISTER_RETRY));
    let silent_until = REGISTER_RETRY + SILENCE_LIMIT;
    assert_eq!(c.next_deadline(), Some(REGISTER_RETRY + KEEPALIVE_INTERVAL));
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
    let mut c = RelayClient::new(Some(id(0)));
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
    let mut c = RelayClient::new(Some(id(0)));
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    let t30 = Duration::from_secs(30);
    let moved = c.on_datagram(t30, &pong(4001));
    assert!(matches!(moved, Some(ClientEvent::AddrChanged { .. })));
    assert!(c.next_deadline() <= Some(t30), "register is due now");
    assert!(c.poll_register(t30));
    sent(&mut c, [8; 16]);
    c.on_datagram(t30, &reg_ok([8; 16], 2));
    assert_eq!(token_of(&c), Some(Token::from_bytes([2; 8])));
    assert!(!c.poll_register(t30));
}

/// Rule 16: a spoofed PONG never drops the token; repeats cost one REGISTER per retry.
#[test]
fn a_spoofed_pong_keeps_the_token_and_is_rate_limited() {
    let mut c = RelayClient::new(Some(id(0)));
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    let t = Duration::from_secs(10);
    c.on_datagram(t, &pong(4001));
    assert!(c.poll_register(t));
    c.on_datagram(t, &pong(4002));
    assert!(!c.poll_register(t + Duration::from_secs(1)));
    assert!(c.poll_register(t + REGISTER_RETRY));
    assert_eq!(token_of(&c), Some(Token::from_bytes([1; 8])));
}

#[test]
fn recv_yields_the_packet_range() {
    let mut c = RelayClient::new(Some(id(0)));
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

/// A `COOKIE` from relay `id(0)`, the id every pinned client here expects.
fn cookie_msg(cookie: [u8; 16], nonce: [u8; 16]) -> Vec<u8> {
    cookie_from(Some(id(0)), cookie, nonce)
}

fn cookie_from(relay_id: Option<NodeId>, cookie: [u8; 16], nonce: [u8; 16]) -> Vec<u8> {
    let mut wire = Vec::new();
    encode(
        &RelayMsg::Cookie {
            cookie,
            nonce,
            relay_id,
        },
        &mut wire,
    );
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
    let mut c = RelayClient::new(Some(id(0)));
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
    assert_eq!(
        c.next_deadline(),
        Some(Duration::ZERO),
        "due now, not after the retry"
    );
    assert!(c.poll_register(t));
    out.clear();
    c.register(&node(1), [2; 16], 1, &mut out);
    assert_eq!(cookie_in(&out), Some([9; 16]));
}

/// Rule 22, registered: a rebind's `REGISTER` gets a `COOKIE`; the next one is due at once,
/// not after [`REGISTER_RETRY`], and the token stays until its `REG_OK`.
#[test]
fn a_cookie_while_registered_reregisters_at_once() {
    let mut c = RelayClient::new(Some(id(0)));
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
    assert!(
        c.next_deadline() <= Some(t1),
        "due now, not after the retry"
    );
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
    let mut c = RelayClient::new(Some(id(0)));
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

/// 10-netcore.md, rule 10: a stall probe goes out at once, due or not, and only with a token.
#[test]
fn a_keepalive_now_goes_out_only_while_registered() {
    let mut c = RelayClient::new(Some(id(0)));
    let mut out = Vec::new();
    assert!(!c.keepalive_now(Duration::ZERO, &mut out));
    assert!(out.is_empty());
    assert_eq!(c.keepalive_deadline(), None);
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    let t = Duration::from_secs(3);
    assert!(c.keepalive_now(t, &mut out));
    assert!(matches!(decode(&out), Ok(RelayMsg::Keepalive { .. })));
    assert_eq!(c.keepalive_deadline(), Some(t + KEEPALIVE_INTERVAL));
    c.on_datagram(t + Duration::from_millis(30), &pong(4000));
    assert_eq!(c.rtt(), Some(Duration::from_millis(30)));
}
