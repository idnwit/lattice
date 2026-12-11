#![doc = include_str!("../README.md")]

use ed25519_dalek::{SigningKey, VerifyingKey};
use lattice_link_contract::NodeId;
use std::fmt;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Length of an X25519 key in bytes.
pub const X25519_LEN: usize = 32;

/// Node identity key errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    /// The public identity encoding is not canonical, is of small order, or is not in the
    /// main subgroup (docs/specs/core/01-connectivity-control.md, CX-44).
    #[error("invalid identity")]
    InvalidIdentity,
}

/// A node's ed25519 secret seed. `Debug` never prints it; it is wiped on drop.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct NodeKey([u8; 32]);

impl NodeKey {
    /// Builds the key from its 32 seed bytes.
    #[must_use]
    pub const fn from_seed(seed: [u8; 32]) -> Self {
        Self(seed)
    }

    /// The public identity of this key.
    #[must_use]
    pub fn node_id(&self) -> NodeId {
        NodeId::from_bytes(SigningKey::from_bytes(&self.0).verifying_key().to_bytes())
    }

    /// Signs `message` with this node's ed25519 key.
    ///
    /// This raw signing helper is deliberately domain-agnostic: callers own
    /// domain separation by choosing the exact message they sign. Ed25519 is
    /// deterministic, so equal messages produce equal signatures.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        use ed25519_dalek::Signer as _;
        SigningKey::from_bytes(&self.0).sign(message).to_bytes()
    }

    /// The X25519 static secret (CX-32): the first 32 bytes of SHA-512 of the seed,
    /// unreduced and unclamped. X25519 clamps it on every use (RFC 7748).
    #[must_use]
    pub fn x25519_secret(&self) -> X25519Secret {
        X25519Secret(SigningKey::from_bytes(&self.0).to_scalar_bytes())
    }

    /// The X25519 public key of this key: [`x25519_public`] of its node id.
    ///
    /// # Errors
    ///
    /// [`IdentityError::InvalidIdentity`] when the public key is not a valid connectivity
    /// identity. Never for a key derived honestly, but not impossible in principle.
    pub fn x25519_public(&self) -> Result<[u8; X25519_LEN], IdentityError> {
        x25519_public(&self.node_id())
    }
}

impl Clone for NodeKey {
    /// Controlled secret duplication for composition roots that must share one
    /// node identity between independent consumers. Both copies are owned
    /// `NodeKey` values and zeroize themselves on drop; no intermediate
    /// unzeroized seed copy is exposed.
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

impl fmt::Debug for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("NodeKey").field(&self.node_id()).finish()
    }
}

/// The X25519 static secret (CX-32): unclamped first 32 bytes of SHA-512 of the
/// ed25519 seed. `Debug` never prints it; it is wiped on drop.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct X25519Secret([u8; X25519_LEN]);

impl X25519Secret {
    /// The 32 scalar bytes, for the handshake's X25519.
    ///
    /// This is sensitive secret key material. It exists only because the Noise
    /// implementation's external `snow` Diffie-Hellman boundary requires raw key
    /// bytes; it is an inward-facing export for the crypto implementation, never a
    /// general-purpose accessor. Callers must not copy, log, or persist it.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; X25519_LEN] {
        &self.0
    }
}

impl fmt::Debug for X25519Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("X25519Secret(<redacted>)")
    }
}

/// The X25519 public key of a node identity (CX-32): the Montgomery birational image
/// of its ed25519 public key, equivalent to libsodium `crypto_sign_ed25519_pk_to_curve25519`.
///
/// # Errors
///
/// [`IdentityError::InvalidIdentity`] unless the encoding is canonical, the point is not of
/// small order and it belongs to the main subgroup (CX-44).
pub fn x25519_public(node: &NodeId) -> Result<[u8; X25519_LEN], IdentityError> {
    let bytes: &[u8; 32] = node
        .as_ref()
        .first_chunk::<32>()
        .ok_or(IdentityError::InvalidIdentity)?;
    let key = VerifyingKey::from_bytes(bytes).map_err(|_| IdentityError::InvalidIdentity)?;
    let point = key.to_edwards();
    // Decompression reduces `y` modulo p and accepts `x = 0` with the sign bit set, so
    // canonical means: compressing the point gives the same bytes.
    let canonical = point.compress().to_bytes() == *bytes;
    if !canonical || point.is_small_order() || !point.is_torsion_free() {
        return Err(IdentityError::InvalidIdentity);
    }
    Ok(key.to_montgomery().to_bytes())
}

/// Verifies an ed25519 `signature` by `node` over `message`, with the connectivity
/// identity validity rule applied first.
///
/// This is the identity-owned verification boundary every consumer must use instead of
/// parsing a `VerifyingKey` independently: a node id that fails the CX-44 validity
/// checks (non-canonical, small-order, or outside the main subgroup) never verifies
/// anything, even when raw ed25519 point parsing alone would accept the encoding.
/// Only after that check does strict ed25519 verification run, rejecting non-canonical
/// signatures and small-order encodings.
#[must_use]
pub fn verify_signature(node: &NodeId, message: &[u8], signature: &[u8; 64]) -> bool {
    if x25519_public(node).is_err() {
        return false;
    }
    let Some(bytes) = node.as_ref().first_chunk::<32>() else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_bytes(bytes) else {
        return false;
    };
    key.verify_strict(message, &ed25519_dalek::Signature::from_bytes(signature))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use curve25519_dalek::constants::EIGHT_TORSION;
    use curve25519_dalek::edwards::CompressedEdwardsY;

    fn hex(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (b, pair) in out.iter_mut().zip(s.as_bytes().chunks(2)) {
            *b = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        }
        out
    }

    /// RFC 8032 § 7.1 TEST 1 seed; vectors produced with libsodium
    /// `crypto_sign_ed25519_pk_to_curve25519` / `sk_to_curve25519`.
    const SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    const ED_PK: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const X_PK: &str = "d85e07ec22b0ad881537c2f44d662d1a143cf830c57aca4305d85c7a90f6b62e";
    const X_SK: &str = "307c83864f2833cb427a2ef1c00a013cfdff2768d980c0a3a520f006904de94f";

    fn clamp(mut s: [u8; 32]) -> [u8; 32] {
        s[0] &= 248;
        s[31] &= 127;
        s[31] |= 64;
        s
    }

    #[test]
    fn public_image_matches_libsodium() {
        let key = NodeKey::from_seed(hex(SEED));
        assert_eq!(key.node_id().as_ref(), &hex(ED_PK), "case=ed_pk");
        assert_eq!(x25519_public(&key.node_id()), Ok(hex(X_PK)), "case=x_pk");
        assert_eq!(key.x25519_public(), Ok(hex(X_PK)), "case=self");
    }

    #[test]
    fn secret_once_clamped_matches_libsodium() {
        let secret = NodeKey::from_seed(hex(SEED)).x25519_secret();
        assert_eq!(clamp(*secret.as_bytes()), hex(X_SK), "case=x_sk");
    }

    #[test]
    fn small_order_public_keys_are_rejected() {
        // The ed25519 identity point encodes as y = 1.
        let mut identity = [0u8; 32];
        identity[0] = 1;
        let node = NodeId::from_bytes(identity);
        assert_eq!(
            x25519_public(&node),
            Err(IdentityError::InvalidIdentity),
            "case=identity"
        );
    }

    #[test]
    fn non_canonical_public_keys_are_rejected() {
        // y = 1 + p encodes the identity point non-canonically (p = 2^255 - 19).
        // p + 1 = 2^255 - 18; little-endian bytes of (2^255 - 18):
        let mut bytes = [0u8; 32];
        bytes[31] = 0x80; // 2^255
        // subtract 18
        let mut borrow = 18_i16;
        for b in bytes.iter_mut() {
            let v = i16::from(*b) - borrow;
            if v < 0 {
                *b = (v + 256) as u8;
                borrow = 1;
            } else {
                *b = v as u8;
                borrow = 0;
            }
        }
        let node = NodeId::from_bytes(bytes);
        assert_eq!(
            x25519_public(&node),
            Err(IdentityError::InvalidIdentity),
            "case=non-canonical identity"
        );
    }

    #[test]
    fn torsion_aliases_are_rejected() {
        let key = NodeKey::from_seed(hex(SEED));
        let bytes: [u8; 32] = key.node_id().as_ref().first_chunk::<32>().copied().unwrap();
        let point = CompressedEdwardsY(bytes).decompress().unwrap();
        for (i, t) in EIGHT_TORSION.iter().enumerate().skip(1) {
            let alias = NodeId::from_bytes((point + t).compress().to_bytes());
            assert_eq!(
                x25519_public(&alias),
                Err(IdentityError::InvalidIdentity),
                "case=torsion {i}"
            );
        }
    }

    #[test]
    fn raw_sign_verifies_with_the_public_identity() {
        use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};

        let key = NodeKey::from_seed([7; 32]);
        let public =
            VerifyingKey::from_bytes(key.node_id().as_ref().first_chunk::<32>().unwrap()).unwrap();
        let signature = Signature::from_bytes(&key.sign(b"lattice test message"));
        assert!(
            public.verify(b"lattice test message", &signature).is_ok(),
            "case=valid"
        );
        assert!(
            public.verify(b"other", &signature).is_err(),
            "case=wrong_message"
        );
    }

    #[test]
    fn verify_signature_applies_cx44_before_strict_ed25519() {
        let key = NodeKey::from_seed([7; 32]);
        let message = b"lattice test message";
        let signature = key.sign(message);
        assert!(
            verify_signature(&key.node_id(), message, &signature),
            "case=valid"
        );
        assert!(
            !verify_signature(&key.node_id(), b"other", &signature),
            "case=wrong_message"
        );
        // The small-order identity point parses as ed25519 but is invalid under
        // CX-44, so it never verifies even a well-formed signature encoding.
        let mut small_order = [0u8; 32];
        small_order[0] = 1;
        let weak = NodeId::from_bytes(small_order);
        assert!(
            ed25519_dalek::VerifyingKey::from_bytes(&small_order).is_ok(),
            "case=raw parsing accepts"
        );
        assert!(
            !verify_signature(&weak, message, &signature),
            "case=cx44 invalid"
        );
    }

    #[test]
    fn debug_never_prints_secret_bytes() {
        let key = NodeKey::from_seed([9; 32]);
        let shown = format!("{key:?} {:?}", key.x25519_secret());
        assert!(!shown.contains("0909"), "shown={shown}");
    }
}
