//! Relay connect-proof signing and verification (CX-12).
//!
//! The proof preimage is exactly the domain-separation bytes
//! [`RELAY_CONNECT_DOMAIN`] followed by the relay-issued 32-byte challenge
//! nonce. This module is the single owner of that domain string: both the
//! signer and the verifier here use it, and the sans-IO relay crate stays
//! free of any cryptographic or domain-formatting knowledge.

use lattice_identity::{NodeKey, verify_signature};
use lattice_link_contract::NodeId;

/// Exact relay challenge nonce length in bytes (CX-12, `RELAY_NONCE_BYTES`).
pub const RELAY_NONCE_BYTES: usize = 32;
/// Exact ed25519 connect-proof signature length (`RELAY_SIGNATURE_BYTES`).
pub const RELAY_SIGNATURE_BYTES: usize = 64;
/// Domain separation prefix of the relay connect proof (CX-12).
///
/// The signed preimage is exactly these bytes followed by the nonce; nothing
/// else is hashed in.
pub const RELAY_CONNECT_DOMAIN: &[u8] = b"lattice/1 relay-connect";

/// The exact preimage bytes of a relay connect proof: domain then nonce.
#[must_use]
pub fn relay_proof_preimage(
    nonce: &[u8; RELAY_NONCE_BYTES],
) -> [u8; RELAY_CONNECT_DOMAIN.len() + RELAY_NONCE_BYTES] {
    let mut preimage = [0u8; RELAY_CONNECT_DOMAIN.len() + RELAY_NONCE_BYTES];
    let (head, tail) = preimage.split_at_mut(RELAY_CONNECT_DOMAIN.len());
    head.copy_from_slice(RELAY_CONNECT_DOMAIN);
    tail.copy_from_slice(nonce);
    preimage
}

/// Signs a relay connect proof for `nonce` (CX-12) with `key`.
///
/// The signature is ed25519 over exactly [`relay_proof_preimage`]: the
/// domain-separation bytes followed by the nonce. Ed25519 is deterministic:
/// the same key and nonce always produce the same signature, which is correct
/// here because freshness comes from the relay-issued single-use nonce, not
/// from signing randomness.
#[must_use]
pub fn sign_relay_proof(
    key: &NodeKey,
    nonce: &[u8; RELAY_NONCE_BYTES],
) -> [u8; RELAY_SIGNATURE_BYTES] {
    key.sign(&relay_proof_preimage(nonce))
}

/// Verifies a relay connect proof (CX-12): `signature` must be a valid
/// ed25519 signature by `peer` over exactly `lattice/1 relay-connect`
/// followed by `nonce`.
///
/// Verification goes through the identity-owned [`verify_signature`] boundary:
/// the CX-44 identity validity rule applies first, then strict ed25519
/// verification, so proof verification never admits malleable encodings, weak
/// keys, or identities that are invalid for connectivity even when raw ed25519
/// point parsing alone would accept them. Returns `false` for any invalid key
/// encoding or signature instead of failing noisily: a bad proof is an ordinary
/// reject, never an error the caller must handle.
#[must_use]
pub fn verify_relay_proof(
    peer: &NodeId,
    nonce: &[u8; RELAY_NONCE_BYTES],
    signature: &[u8; RELAY_SIGNATURE_BYTES],
) -> bool {
    verify_signature(peer, &relay_proof_preimage(nonce), signature)
}

/// Production relay verifier as a plain function: ed25519 connect proofs
/// over the exact CX-12 preimage, strict verification, nothing else accepted.
///
/// This is the real authentication composition for `lattice-relay-proto`'s
/// verification boundary, the inverse of [`sign_relay_proof`]. Pass it
/// by name to `RelayServerEngine::with_verifier` — the relay crate's blanket
/// impl makes any such function a `RelayVerifier`. It is stateless and
/// deterministic and performs no I/O.
#[must_use]
pub fn relay_proof_decision(
    peer: &NodeId,
    nonce: &[u8; RELAY_NONCE_BYTES],
    signature: &[u8; RELAY_SIGNATURE_BYTES],
) -> lattice_relay_proto::VerifyDecision {
    if verify_relay_proof(peer, nonce, signature) {
        lattice_relay_proto::VerifyDecision::Accept
    } else {
        lattice_relay_proto::VerifyDecision::Reject
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8032 § 7.1 TEST 1 seed.
    const SEED: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c,
        0xc4, 0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae,
        0x7f, 0x60,
    ];

    /// Known-answer vector: ed25519 signature by the RFC 8032 TEST 1 key over
    /// `b"lattice/1 relay-connect" || [7u8; 32]`, produced with ed25519-dalek
    /// and fixed here so any preimage or domain regression breaks the test.
    const KAT_SIGNATURE: [u8; 64] = [
        11, 118, 103, 119, 118, 14, 157, 79, 81, 134, 201, 214, 16, 136, 121, 223, 21, 142, 80,
        174, 153, 237, 6, 53, 138, 96, 228, 57, 199, 92, 187, 126, 38, 203, 168, 4, 202, 26, 147,
        97, 70, 55, 42, 44, 178, 138, 213, 97, 129, 207, 129, 128, 3, 188, 22, 195, 41, 43, 86, 65,
        18, 135, 132, 11,
    ];

    #[test]
    fn sign_matches_known_answer_vector() {
        let key = NodeKey::from_seed(SEED);
        let nonce = [7u8; 32];
        assert_eq!(
            sign_relay_proof(&key, &nonce),
            KAT_SIGNATURE,
            "case=kat_sign"
        );
        assert!(
            verify_relay_proof(&key.node_id(), &nonce, &KAT_SIGNATURE),
            "case=kat_verify"
        );
    }

    #[test]
    fn nonce_and_signature_lengths_are_the_protocol_constants() {
        assert_eq!(RELAY_NONCE_BYTES, 32, "case=nonce_len");
        assert_eq!(RELAY_SIGNATURE_BYTES, 64, "case=signature_len");
        assert_eq!(
            RELAY_CONNECT_DOMAIN, b"lattice/1 relay-connect",
            "case=domain"
        );
    }

    #[test]
    fn preimage_is_exactly_domain_then_nonce() {
        let nonce = [3u8; 32];
        let preimage = relay_proof_preimage(&nonce);
        assert_eq!(
            &preimage[..RELAY_CONNECT_DOMAIN.len()],
            b"lattice/1 relay-connect",
            "case=domain"
        );
        assert_eq!(
            &preimage[RELAY_CONNECT_DOMAIN.len()..],
            &nonce,
            "case=nonce"
        );
        assert_eq!(preimage.len(), 23 + 32, "case=exact_len");
    }

    #[test]
    fn wrong_nonce_key_or_signature_are_rejected() {
        let key = NodeKey::from_seed(SEED);
        let nonce = [7u8; 32];
        let signature = sign_relay_proof(&key, &nonce);
        assert!(
            !verify_relay_proof(&key.node_id(), &[8u8; 32], &signature),
            "case=wrong_nonce"
        );
        let other = NodeKey::from_seed([9; 32]);
        assert!(
            !verify_relay_proof(&other.node_id(), &nonce, &signature),
            "case=wrong_key"
        );
        let mut bad = signature;
        bad[0] ^= 1;
        assert!(
            !verify_relay_proof(&key.node_id(), &nonce, &bad),
            "case=bad_signature"
        );
    }

    /// A peer id that is invalid under CX-44 is rejected even when raw ed25519
    /// point parsing alone accepts the encoding: verification must go through
    /// the identity validity rule first.
    #[test]
    fn cx44_invalid_identities_are_rejected_despite_parseable_encodings() {
        let nonce = [7u8; 32];
        // The small-order identity point (y = 1) parses as an ed25519 key.
        let mut small_order = [0u8; 32];
        small_order[0] = 1;
        assert!(
            ed25519_dalek::VerifyingKey::from_bytes(&small_order).is_ok(),
            "case=raw parsing accepts"
        );
        let weak = NodeId::from_bytes(small_order);
        let signature = [0u8; RELAY_SIGNATURE_BYTES];
        assert!(
            !verify_relay_proof(&weak, &nonce, &signature),
            "case=small order identity"
        );
        assert_eq!(
            relay_proof_decision(&weak, &nonce, &signature),
            lattice_relay_proto::VerifyDecision::Reject,
            "case=decision rejects"
        );
    }

    #[test]
    fn malleable_signature_encodings_are_rejected() {
        let key = NodeKey::from_seed(SEED);
        let nonce = [7u8; 32];
        let mut signature = sign_relay_proof(&key, &nonce);
        // Add the group order L to S: a malleable but equation-valid encoding
        // that strict verification must reject.
        const L: [u8; 32] = [
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9,
            0xde, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x10,
        ];
        let mut carry = 0u16;
        for i in 0..32 {
            let sum = u16::from(signature[32 + i]) + u16::from(L[i]) + carry;
            signature[32 + i] = (sum & 0xff) as u8;
            carry = sum >> 8;
        }
        assert!(
            !verify_relay_proof(&key.node_id(), &nonce, &signature),
            "case=malleable_s"
        );
    }

    #[test]
    fn relay_proof_decision_is_the_protocol_verifier() {
        use lattice_relay_proto::VerifyDecision;
        let key = NodeKey::from_seed(SEED);
        let nonce = [7u8; 32];
        let signature = sign_relay_proof(&key, &nonce);
        assert_eq!(
            relay_proof_decision(&key.node_id(), &nonce, &signature),
            VerifyDecision::Accept,
            "case=accept"
        );
        assert_eq!(
            relay_proof_decision(&key.node_id(), &[1; 32], &signature),
            VerifyDecision::Reject,
            "case=reject"
        );
    }

    /// Full sans-IO engine composition with real ed25519 keys: client signer
    /// and server verifier both come from this crate, the relay engines drive
    /// the CX-12 challenge-response in between.
    #[test]
    fn ed25519_composition_registers_through_real_engines() {
        use lattice_relay_proto::{
            RelayClientEngine, RelayClientOutput, RelayFrame, RelayServerConfig, RelayServerEngine,
        };
        use std::net::SocketAddr;
        use std::time::Duration;

        let relay_addr: SocketAddr = "127.0.0.1:7400".parse().unwrap();
        let client_addr: SocketAddr = "127.0.0.1:7401".parse().unwrap();
        let alice = NodeKey::from_seed(SEED);
        let mut client = {
            let key = NodeKey::from_seed(SEED);
            RelayClientEngine::new(alice.node_id(), relay_addr, move |nonce: &[u8; 32]| {
                sign_relay_proof(&key, nonce)
            })
        };
        let mut next = 0u64;
        let fill = move |out: &mut [u8; 32]| {
            next = next.wrapping_add(1);
            out.fill(0);
            out[..8].copy_from_slice(&next.to_be_bytes());
        };
        let mut server = RelayServerEngine::with_verifier(
            RelayServerConfig::default(),
            relay_proof_decision,
            fill,
        );

        // Hello -> challenge -> proof -> accept, all through the real verifier.
        let out = client.connect(Duration::ZERO);
        let Some(RelayClientOutput::Transmit(hello)) = out.first() else {
            panic!("case=hello");
        };
        let frame = RelayFrame::<NodeId>::decode(hello.bytes()).unwrap();
        let replies = server.handle_at(client_addr, frame, Duration::ZERO);
        let challenge = RelayFrame::<NodeId>::decode(replies[0].bytes()).unwrap();
        let out = client.handle_frame(relay_addr, challenge, Duration::ZERO);
        let Some(RelayClientOutput::Transmit(proof)) = out.first() else {
            panic!("case=proof");
        };
        let frame = RelayFrame::<NodeId>::decode(proof.bytes()).unwrap();
        let replies = server.handle_at(client_addr, frame, Duration::ZERO);
        assert_eq!(server.registration_count(), 1, "case=registered");
        let accept = RelayFrame::<NodeId>::decode(replies[0].bytes()).unwrap();
        let out = client.handle_frame(relay_addr, accept, Duration::ZERO);
        assert!(
            matches!(out.first(), Some(RelayClientOutput::Registered { .. })),
            "case=accept"
        );

        // A wrong-key proof never registers.
        let mallory = NodeKey::from_seed([8; 32]);
        let proof = RelayFrame::ConnectProof {
            peer: alice.node_id(),
            nonce: [1; 32],
            signature: sign_relay_proof(&mallory, &[1; 32]),
        };
        server.handle_at(
            client_addr,
            RelayFrame::ConnectHello {
                peer: alice.node_id(),
            },
            Duration::ZERO,
        );
        server.handle_at(client_addr, proof, Duration::ZERO);
        assert_eq!(server.registration_count(), 1, "case=forgery_rejected");
    }

    #[test]
    fn invalid_peer_encodings_are_rejected_not_errors() {
        let key = NodeKey::from_seed(SEED);
        let nonce = [7u8; 32];
        let signature = sign_relay_proof(&key, &nonce);
        // The ed25519 identity point encodes as y = 1: valid compression but a
        // small-order key strict verification refuses.
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert!(
            !verify_relay_proof(&NodeId::from_bytes(identity), &nonce, &signature),
            "case=small_order_key"
        );
    }
}
