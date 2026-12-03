//! Known-answer and rule tests for the node key on the link (16-link-handshake.md, rules 2,
//! 4, 5 and 11).
//!
//! Conversion vectors: libsodium 1.0.20 (Homebrew), a C program that runs, per seed,
//! `crypto_sign_seed_keypair`, `crypto_sign_ed25519_pk_to_curve25519` and
//! `crypto_sign_ed25519_sk_to_curve25519`, and `crypto_scalarmult` for the Diffie-Hellman of
//! seeds 1 and 7 (the same 32 bytes either way round). Seed `9d61…7f60` is RFC 8032 § 7.1
//! TEST 1; its `ed_pk` matches the RFC.
//!
//! `tag_key` and `tag` vectors: Python 3.14 `hashlib`, independent of the `blake2` crate:
//! `tag_key = blake2s(b"lattice/1 link tag key" + dh, digest_size=32)` and
//! `tag = blake2s(b"lattice/1 link tag" + responder + ephemeral + sender, key=tag_key,
//! digest_size=8)`, with `dh` the libsodium vector above.

use super::*;
use crate::{NODE_ID_LEN, SecretKeyBytes};
use curve25519_dalek::constants::EIGHT_TORSION;
use curve25519_dalek::edwards::CompressedEdwardsY;

/// One libsodium vector: seed, ed25519 public key, X25519 public key, X25519 secret
/// (clamped by libsodium).
struct Vector {
    seed: &'static str,
    ed_pk: &'static str,
    x_pk: &'static str,
    x_sk: &'static str,
}

const VECTORS: [Vector; 3] = [
    Vector {
        seed: "0101010101010101010101010101010101010101010101010101010101010101",
        ed_pk: "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c",
        x_pk: "1b1b58dd50ea14b60da17b790cd02754d970c9bab864ebb3c0f3016fe51d3f57",
        x_sk: "58e86efb75fa4e2c410f46e16de9f6acae1a1703528651b69bc176c088bef36e",
    },
    Vector {
        seed: "0707070707070707070707070707070707070707070707070707070707070707",
        ed_pk: "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
        x_pk: "761d88ec830413919dfe9d4d1d56f17e653c8c994082df5b137b90a0ae6edf74",
        x_sk: "28ad39fefd7fa3e200a9c626eef599e61a2d055c48a8288a4e7e4c4bca392878",
    },
    Vector {
        seed: "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        ed_pk: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        x_pk: "d85e07ec22b0ad881537c2f44d662d1a143cf830c57aca4305d85c7a90f6b62e",
        x_sk: "307c83864f2833cb427a2ef1c00a013cfdff2768d980c0a3a520f006904de94f",
    },
];

/// libsodium `crypto_scalarmult` of seed 1's X25519 secret and seed 7's public key.
const DH_1_7: &str = "e284c1ca053c4d5f1b237b5e23f68040b995fba4654da81f3b32dda1ca8bce31";

/// Python `hashlib` (module docs) over [`DH_1_7`].
const TAG_KEY_1_7: &str = "3145740f5fb1ec06c4356ee6b395602dcaf82360399fc3ba648496514e447c6d";

fn hex(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (b, pair) in out.iter_mut().zip(s.as_bytes().chunks(2)) {
        *b = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    }
    out
}

fn key(seed: &str) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new(hex(seed)))
}

/// RFC 7748 § 5 `decodeScalar25519`, as libsodium's `sk_to_curve25519` applies it.
fn clamp(mut s: [u8; 32]) -> [u8; 32] {
    s[0] &= 248;
    s[31] &= 127;
    s[31] |= 64;
    s
}

fn node_id(bytes: [u8; NODE_ID_LEN]) -> NodeId {
    NodeId::try_from_bytes(bytes).unwrap()
}

#[test]
fn x25519_public_matches_libsodium_pk_to_curve25519() {
    for v in &VECTORS {
        let id = key(v.seed).node_id();
        assert_eq!(id.as_bytes(), &hex(v.ed_pk), "case={}", v.seed);
        assert_eq!(id.x25519_public(), Ok(hex(v.x_pk)), "case={}", v.seed);
    }
}

#[test]
fn x25519_secret_once_clamped_matches_libsodium_sk_to_curve25519() {
    for v in &VECTORS {
        let secret = key(v.seed).x25519_secret();
        assert_eq!(clamp(*secret.as_bytes()), hex(v.x_sk), "case={}", v.seed);
    }
}

/// Rule 2: unclamped. At least one vector's raw bytes differ from their clamped form, so the
/// secret is not clamped before X25519 clamps it.
#[test]
fn x25519_secret_is_unclamped() {
    let raw: Vec<[u8; 32]> = VECTORS
        .iter()
        .map(|v| *key(v.seed).x25519_secret().as_bytes())
        .collect();
    assert!(raw.iter().any(|s| clamp(*s) != *s));
}

/// Rule 2: the secret and the public key are one X25519 pair; the shared secret equals
/// libsodium's `crypto_scalarmult`.
#[test]
fn the_x25519_pair_agrees_with_libsodium_scalarmult() {
    let (a, b) = (key(VECTORS[0].seed), key(VECTORS[1].seed));
    let dh = |k: &NodeKey, peer: &NodeKey| {
        let public = peer.node_id().x25519_public().unwrap();
        curve25519_dalek::montgomery::MontgomeryPoint(public)
            .mul_clamped(*k.x25519_secret().as_bytes())
            .to_bytes()
    };
    assert_eq!(dh(&a, &b), hex(DH_1_7));
    assert_eq!(dh(&b, &a), hex(DH_1_7));
}

/// Rule 4, invariant 5 (key part): `A + T` for an 8-torsion point `T` is a valid ed25519
/// point but no link key. The INIT-level drop is lattice-link's (step 3).
#[test]
fn a_torsion_alias_is_refused() {
    let a = key(VECTORS[0].seed).node_id();
    let point = CompressedEdwardsY(*a.as_bytes()).decompress().unwrap();
    for (i, t) in EIGHT_TORSION.iter().enumerate().skip(1) {
        let alias = node_id((point + t).compress().to_bytes());
        assert_eq!(
            alias.x25519_public(),
            Err(KeyError::InvalidLinkKey),
            "case=T{i}"
        );
    }
}

/// Rule 4: every point of small order is refused, the identity included.
#[test]
fn a_small_order_node_id_has_no_x25519_key() {
    for (i, t) in EIGHT_TORSION.iter().enumerate() {
        let id = node_id(t.compress().to_bytes());
        assert_eq!(
            id.x25519_public(),
            Err(KeyError::InvalidLinkKey),
            "case=T{i}"
        );
    }
}

/// Rule 4, invariant 5 (key part): `y + p` names the same point as `y`; such an encoding
/// parses as a NodeId but is refused on the link.
#[test]
fn a_non_canonical_node_id_is_refused() {
    let mut refused = 0;
    for y in 0u8..=18 {
        // p = 2^255 − 19, little-endian: ed ff … ff 7f. y + p stays below 2^255.
        let mut bytes = [0xff; 32];
        bytes[0] = 0xed + y;
        bytes[31] = 0x7f;
        let Ok(id) = NodeId::try_from_bytes(bytes) else {
            continue;
        };
        assert_eq!(
            id.x25519_public(),
            Err(KeyError::InvalidLinkKey),
            "case=y{y}"
        );
        let canonical = CompressedEdwardsY(bytes).decompress().unwrap();
        if !canonical.is_small_order() {
            refused += 1;
        }
    }
    assert!(
        refused > 0,
        "no non-canonical encoding of a large-order point"
    );
}

/// Rule 4: `−A` passes and shares `A`'s X25519 key, so rule 5 keeps one peer per key.
#[test]
fn a_negated_node_id_shares_its_x25519_key() {
    let a = key(VECTORS[1].seed).node_id();
    let point = CompressedEdwardsY(*a.as_bytes()).decompress().unwrap();
    let neg = node_id((-point).compress().to_bytes());
    assert_ne!(neg, a);
    assert_eq!(neg.x25519_public(), a.x25519_public());
}

/// Rule 11: `tag_key` matches the independent vector and is the same on both sides.
#[test]
fn tag_key_matches_the_rule_11_vector_on_both_sides() {
    let (a, b) = (key(VECTORS[0].seed), key(VECTORS[1].seed));
    let ab = a.tag_key(&b.node_id()).unwrap();
    let ba = b.tag_key(&a.node_id()).unwrap();
    assert_eq!(ab.0, hex(TAG_KEY_1_7));
    assert_eq!(ba.0, hex(TAG_KEY_1_7));
}

/// Rule 11: `tag` vectors, seed 1 initiating to seed 7 (the responder).
#[test]
fn tag_matches_the_rule_11_vectors() {
    let (a, b) = (key(VECTORS[0].seed), key(VECTORS[1].seed));
    let tag_key = a.tag_key(&b.node_id()).unwrap();
    let responder = hex(VECTORS[1].x_pk);
    let ephemeral: [u8; 32] = std::array::from_fn(|i| u8::try_from(i).unwrap());
    let cases = [
        (
            "counting",
            ephemeral,
            [1, 2, 3, 4],
            [0xed, 0xae, 0xfd, 0x13, 0xae, 0xb6, 0x06, 0x0c],
        ),
        (
            "ones",
            [0xff; 32],
            [0, 0, 0, 0],
            [0x17, 0xe0, 0x4b, 0x2c, 0x3f, 0x12, 0xcb, 0x39],
        ),
    ];
    for (name, ephemeral, sender, want) in cases {
        assert_eq!(
            tag_key.tag(&responder, &ephemeral, sender),
            want,
            "case={name}"
        );
    }
}

/// Rule 11: the 8 bytes are BLAKE2s with `nn` = 8, not the first 8 bytes of a 32-byte
/// output (Python: `blake2s(…, digest_size=32).digest()[:8]` = `104e1f6df07a2327`).
#[test]
fn tag_is_an_8_byte_output_not_a_truncation() {
    let (a, b) = (key(VECTORS[0].seed), key(VECTORS[1].seed));
    let tag_key = a.tag_key(&b.node_id()).unwrap();
    let ephemeral: [u8; 32] = std::array::from_fn(|i| u8::try_from(i).unwrap());
    let tag = tag_key.tag(&hex(VECTORS[1].x_pk), &ephemeral, [1, 2, 3, 4]);
    assert_ne!(tag, [0x10, 0x4e, 0x1f, 0x6d, 0xf0, 0x7a, 0x23, 0x27]);
}

/// Rule 11: every input changes the tag.
#[test]
fn tag_changes_with_every_input() {
    let (a, b) = (key(VECTORS[0].seed), key(VECTORS[1].seed));
    let tag_key = a.tag_key(&b.node_id()).unwrap();
    let other_key = a.tag_key(&key(VECTORS[2].seed).node_id()).unwrap();
    let base = tag_key.tag(&[1; 32], &[2; 32], [3; 4]);
    let cases = [
        ("tag_key", other_key.tag(&[1; 32], &[2; 32], [3; 4])),
        ("responder", tag_key.tag(&[9; 32], &[2; 32], [3; 4])),
        ("ephemeral", tag_key.tag(&[1; 32], &[9; 32], [3; 4])),
        ("sender", tag_key.tag(&[1; 32], &[2; 32], [9; 4])),
    ];
    for (name, tag) in cases {
        assert_ne!(tag, base, "case={name}");
    }
}

/// Rules 4 and 11: no `tag_key` for a peer that is no link key.
#[test]
fn tag_key_refuses_a_peer_that_is_no_link_key() {
    let small = node_id(EIGHT_TORSION[1].compress().to_bytes());
    assert_eq!(
        key(VECTORS[0].seed).tag_key(&small).map(|_| ()),
        Err(KeyError::InvalidLinkKey)
    );
}

/// Rule 5: an all-zero Diffie-Hellman result is not contributory.
#[test]
fn an_all_zero_diffie_hellman_is_not_contributory() {
    assert!(!contributory(&[0; 32]));
    let mut one = [0; 32];
    one[31] = 1;
    assert!(contributory(&one));
    assert!(contributory(&hex(DH_1_7)));
}

#[test]
fn debug_never_prints_link_secrets() {
    let k = key(VECTORS[0].seed);
    let shown = format!(
        "{:?} {:?}",
        k.x25519_secret(),
        k.tag_key(&key(VECTORS[1].seed).node_id()).unwrap()
    );
    assert_eq!(shown, "X25519Secret(<redacted>) TagKey(<redacted>)");
}

/// Rules 11 and 14: `verify` accepts the vector's tag and refuses it with any one bit
/// flipped.
#[test]
fn tag_verify_accepts_the_vector_and_refuses_a_flipped_bit() {
    let (a, b) = (key(VECTORS[0].seed), key(VECTORS[1].seed));
    let tag_key = a.tag_key(&b.node_id()).unwrap();
    let responder = hex(VECTORS[1].x_pk);
    let ephemeral: [u8; 32] = std::array::from_fn(|i| u8::try_from(i).unwrap());
    let want = [0xed, 0xae, 0xfd, 0x13, 0xae, 0xb6, 0x06, 0x0c];
    assert!(tag_key.verify(&responder, &ephemeral, [1, 2, 3, 4], &want));
    for bit in 0..64 {
        let mut bad = want;
        bad[bit / 8] ^= 1 << (bit % 8);
        assert!(
            !tag_key.verify(&responder, &ephemeral, [1, 2, 3, 4], &bad),
            "case=bit{bit}"
        );
    }
    assert!(!tag_key.verify(&responder, &ephemeral, [1, 2, 3, 5], &want));
}
