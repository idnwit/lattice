//! Relay rule 29 and Relay invariant 13.

use super::*;
use crate::Token;
use crate::codec::{RelayMsg, decode, encode};
use crate::engine::{DEFAULT_TTL, EngineOutput, Now, RelayEngine};
use lattice_key::{NodeKey, SecretKeyBytes};
use std::time::Duration;

fn relay_id() -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([7; 32])).node_id()
}

/// Relay invariant 13: a probe names no node, and a relay answers it with its id.
#[test]
fn a_probe_carries_no_node_identity() {
    let mut out = Vec::new();
    encode_probe([3; 16], 1, &mut out);
    assert_eq!(out.len(), 137, "the size of a REGISTER");
    assert_eq!(out.first(), Some(&0x01), "a REGISTER");
    let (node_id, nonce, sig_and_cookie) = (&out[1..33], &out[33..49], &out[57..]);
    assert_eq!(node_id, &[0; 32][..], "no node id");
    assert_eq!(nonce, &[3; 16][..]);
    assert_eq!(sig_and_cookie, &[0; 80][..], "no signature, no cookie");
    let mut relay = RelayEngine::new(relay_id(), DEFAULT_TTL, [42; 32]);
    let src = "192.0.2.1:4000".parse().unwrap();
    let now = Now::new(Duration::ZERO, 1);
    let EngineOutput::Reply(t) = relay.handle(now, src, &out, Token::from_bytes([1; 8])) else {
        panic!("the relay must answer a probe");
    };
    assert_eq!(t.dst(), src);
    assert_eq!(
        probe_answer(t.bytes(), &[[9; 16], [3; 16]]),
        Some(ProbeAnswer::Relay(relay_id()))
    );
}

/// Rule 19a step 4: only a `COOKIE` that echoes a probe's nonce answers it.
#[test]
fn only_a_cookie_with_a_probe_nonce_answers() {
    let cookie = |nonce, relay_id| {
        let mut out = Vec::new();
        let msg = RelayMsg::Cookie {
            cookie: [5; 16],
            nonce,
            relay_id,
        };
        encode(&msg, &mut out);
        out
    };
    let nonces = [[1; 16], [2; 16]];
    let with_id = cookie([2; 16], Some(relay_id()));
    assert_eq!(
        probe_answer(&with_id, &nonces),
        Some(ProbeAnswer::Relay(relay_id()))
    );
    let no_id = cookie([1; 16], None);
    assert_eq!(probe_answer(&no_id, &nonces), Some(ProbeAnswer::RelayNoId));
    let other = cookie([3; 16], Some(relay_id()));
    assert_eq!(probe_answer(&other, &nonces), None, "another nonce");
    assert_eq!(probe_answer(&[0x40, 1, 2], &nonces), None, "QUIC");
    assert!(decode(&with_id).is_ok());
}
