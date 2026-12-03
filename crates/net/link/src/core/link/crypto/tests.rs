#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::*;
use crate::core::link::entropy::Entropy;
use snow::Builder;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn resolver() -> Box<Resolver> {
    Box::new(Resolver::new(Draw::new(Entropy::Seeded([7; 32]))))
}

/// cacophony's `Noise_IK_25519_ChaChaPoly_BLAKE2s` vector (snow 0.10.3,
/// `tests/vectors/cacophony.txt`): our X25519, ChaChaPoly and BLAKE2s give its bytes.
#[test]
fn the_resolver_matches_the_cacophony_ik_vector() {
    let params: snow::params::NoiseParams = "Noise_IK_25519_ChaChaPoly_BLAKE2s".parse().unwrap();
    let prologue = hex("4a6f686e2047616c74");
    let init_static = hex("e61ef9919cde45dd5f82166404bd08e38bceb5dfdfded0a34c8df7ed542214d1");
    let init_eph = hex("893e28b9dc6ca8d611ab664754b8ceb7bac5117349a4439a6b0569da977c464a");
    let remote = hex("31e0303fd6418d2f8c0e78b91f22e8caed0fbe48656dcf4767e4834f701b8f62");
    let resp_static = hex("4a3acbfdb163dec651dfa3194dece676d437029c62a408b4c5ea9114246e4893");
    let resp_eph = hex("bbdb4cdbd309f1a1f2e1456967fe288cadd6f712d65dc7b7793d5e63da6b375b");
    let mut init = Builder::with_resolver(params.clone(), resolver())
        .local_private_key(&init_static)
        .unwrap()
        .remote_public_key(&remote)
        .unwrap()
        .prologue(&prologue)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&init_eph)
        .build_initiator()
        .unwrap();
    let mut resp = Builder::with_resolver(params, resolver())
        .local_private_key(&resp_static)
        .unwrap()
        .prologue(&prologue)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&resp_eph)
        .build_responder()
        .unwrap();
    let messages = [
        (
            "4c756477696720766f6e204d69736573",
            "ca35def5ae56cec33dc2036731ab14896bc4c75dbb07a61f879f8e3afa4c79440b03ddc7aac5123d06a1b23b71670e32e76c28239a7ca4ac8f784de7e44c1adbfc6e83fef7352a58d9d56157400c0a737b1d171ce368229c7b752ac25b8faf4eca690f6d896f543be02c996ab2b86b76",
        ),
        (
            "4d757272617920526f746862617264",
            "95ebc60d2b1fa672c1f46a8aa265ef51bfe38e7ccb39ec5be34069f144808843d9b5a8927f0ac9655ef76833bc7e5561f42e691ac8404efd6fbd6308b6a27c",
        ),
    ];
    let mut buf = [0; 512];
    let mut out = [0; 512];
    let (payload, cipher) = messages[0];
    let n = init.write_message(&hex(payload), &mut buf).unwrap();
    assert_eq!(buf[..n], hex(cipher)[..], "case=msg0");
    let m = resp.read_message(&buf[..n], &mut out).unwrap();
    assert_eq!(out[..m], hex(payload)[..], "case=msg0 read");
    let (payload, cipher) = messages[1];
    let n = resp.write_message(&hex(payload), &mut buf).unwrap();
    assert_eq!(buf[..n], hex(cipher)[..], "case=msg1");
    init.read_message(&buf[..n], &mut out).unwrap();
    let hash = hex("48f3cb8bc9319da4ba1e9933991b1c4ed4034f1f126a76d3a1fbcfd7f94248d4");
    assert_eq!(init.get_handshake_hash(), &hash[..]);
    assert_eq!(resp.get_handshake_hash(), &hash[..]);
    // Transport message 2 of the vector: the initiator's first record (nonce 0).
    let init = init.into_stateless_transport_mode().unwrap();
    let n = init
        .write_message(0, &hex("462e20412e20486179656b"), &mut buf)
        .unwrap();
    assert_eq!(
        buf[..n],
        hex("2c256ed08fcd08c2980f954ee4beaccb61c9581340f5dd2fd1cf3b")[..]
    );
}

/// Rule 12: 32 zero bits, then the counter as a 64-bit little-endian integer.
#[test]
fn the_aead_nonce_is_noise_little_endian() {
    let n = noise_nonce(0x0102_0304_0506_0708);
    assert_eq!(n, [0, 0, 0, 0, 8, 7, 6, 5, 4, 3, 2, 1]);
}

/// Rule 5: a Diffie-Hellman with a small-order point is all zero and aborts.
#[test]
fn an_all_zero_diffie_hellman_fails() {
    let mut dh = X25519::default();
    dh.set(&[9; 32]);
    let mut out = [0; 32];
    for point in [[0; 32], {
        let mut one = [0; 32];
        one[0] = 1;
        one
    }] {
        assert!(dh.dh(&point, &mut out).is_err(), "case={point:?}");
    }
    let base = MontgomeryPoint::mul_base_clamped([3; 32]).to_bytes();
    assert!(dh.dh(&base, &mut out).is_ok());
}

/// Rule 10: a cookie opens only with the `mac1` it answers and the responder's key.
#[test]
fn a_cookie_opens_only_for_its_mac1() {
    let (sender, nonce, mac1, cookie) = ([1; 32], [2; 24], [3; 16], [4; 16]);
    let sealed = seal_cookie(&sender, &nonce, &mac1, &cookie).unwrap();
    assert_eq!(open_cookie(&sender, &nonce, &mac1, &sealed), Some(cookie));
    assert_eq!(
        open_cookie(&sender, &nonce, &[0; 16], &sealed),
        None,
        "case=mac1"
    );
    assert_eq!(
        open_cookie(&[9; 32], &nonce, &mac1, &sealed),
        None,
        "case=key"
    );
}
