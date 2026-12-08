//! Relay rule 29 and Relay invariant 13.

use super::*;
use crate::Token;
use crate::codec::{RelayMsg, encode};
use crate::engine::{DEFAULT_TTL, EngineOutput, Now, RelayEngine};
use std::time::Duration;

/// Relay invariant 13: a probe names no node, and a relay answers it with a 33-byte `COOKIE`.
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
    let mut relay = RelayEngine::new(DEFAULT_TTL, [42; 32]);
    let src = "192.0.2.1:4000".parse().unwrap();
    let now = Now::new(Duration::ZERO, 1);
    let EngineOutput::Reply(t) = relay.handle(now, src, &out, Token::from_bytes([1; 8])) else {
        panic!("the relay must answer a probe");
    };
    assert_eq!(t.dst(), src);
    assert_eq!(t.bytes().len(), 33, "rule 21");
    assert!(is_probe_answer(t.bytes(), &[[9; 16], [3; 16]]));
}

/// Rule 19a step 4: only a `COOKIE` that echoes a probe's nonce answers it.
#[test]
fn only_a_cookie_with_a_probe_nonce_answers() {
    let cookie = |nonce| {
        let mut out = Vec::new();
        encode(
            &RelayMsg::Cookie {
                cookie: [5; 16],
                nonce,
            },
            &mut out,
        );
        out
    };
    let nonces = [[1; 16], [2; 16]];
    assert!(is_probe_answer(&cookie([2; 16]), &nonces));
    assert!(is_probe_answer(&cookie([1; 16]), &nonces));
    assert!(!is_probe_answer(&cookie([3; 16]), &nonces), "another nonce");
    assert!(!is_probe_answer(&[0x40, 1, 2], &nonces), "QUIC");
}
