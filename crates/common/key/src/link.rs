//! The node key on the link (16-link-handshake.md › Keys, rules 2, 4–6 and 11; D64): its
//! X25519 image for the Noise_IK handshake, and the `tag` that marks an `INIT` of a trusted
//! pair. `lattice-relay-proto` frames the messages and stays free of crypto.

use crate::{KeyError, NodeId, NodeKey};
use blake2::digest::consts::U8;
use blake2::digest::{Digest, FixedOutput as _, KeyInit as _, Update as _};
use blake2::{Blake2s256, Blake2sMac};
use curve25519_dalek::montgomery::MontgomeryPoint;
use ed25519_dalek::VerifyingKey;
use std::fmt;
use subtle::ConstantTimeEq as _;
use zeroize::{Zeroize as _, ZeroizeOnDrop, Zeroizing};

/// Length of an X25519 key, in bytes.
pub const X25519_LEN: usize = 32;

/// Length of a link `tag`, in bytes: the BLAKE2s output length `nn` (rule 11).
const TAG_LEN: usize = 8;

/// Hashed before the Diffie-Hellman into a `tag_key` (rule 11).
const TAG_KEY_LABEL: &[u8] = b"lattice/1 link tag key";

/// Hashed first into every `tag` (rule 11).
const TAG_LABEL: &[u8] = b"lattice/1 link tag";

/// The link's static X25519 secret (rule 2): the first 32 bytes of SHA-512 of the ed25519
/// seed, unreduced and unclamped. X25519 clamps it on every use (RFC 7748). `Debug` never
/// prints it; it is wiped on drop.
#[derive(zeroize::Zeroize, ZeroizeOnDrop)]
pub struct X25519Secret([u8; X25519_LEN]);

impl X25519Secret {
    /// The 32 scalar bytes, for the handshake's X25519 (16-link-handshake.md, rule 7).
    pub fn as_bytes(&self) -> &[u8; X25519_LEN] {
        &self.0
    }
}

impl fmt::Debug for X25519Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("X25519Secret(<redacted>)")
    }
}

/// The key a pair uses for `tag`s (rule 11): BLAKE2s-256 of a label and the static-static
/// Diffie-Hellman, the same on both sides. `Debug` never prints it; it is wiped on drop.
#[derive(zeroize::Zeroize, ZeroizeOnDrop)]
pub struct TagKey([u8; 32]);

impl TagKey {
    /// The `tag` of one `INIT` (rule 11): keyed BLAKE2s with an 8-byte output (RFC 7693
    /// `nn` = 8, not a truncation) over the label, the responder's static X25519 public key,
    /// the `INIT`'s `ephemeral` and its `sender` index as on the wire.
    pub fn tag(
        &self,
        responder: &[u8; X25519_LEN],
        ephemeral: &[u8; X25519_LEN],
        sender: [u8; 4],
    ) -> [u8; TAG_LEN] {
        // `Blake2sMac<U8>` sets `nn` = 8 in the parameter block: an 8-byte BLAKE2s, keyed with
        // all 32 bytes of the key.
        let mut mac = Blake2sMac::<U8>::new(&self.0.into());
        mac.update(TAG_LABEL);
        mac.update(responder);
        mac.update(ephemeral);
        mac.update(&sender);
        mac.finalize_fixed().into()
    }

    /// Whether `tag` is the `tag` of this `INIT` (rule 14). The comparison takes the same
    /// time whichever byte differs.
    pub fn verify(
        &self,
        responder: &[u8; X25519_LEN],
        ephemeral: &[u8; X25519_LEN],
        sender: [u8; 4],
        tag: &[u8; TAG_LEN],
    ) -> bool {
        self.tag(responder, ephemeral, sender).ct_eq(tag).into()
    }
}

impl fmt::Debug for TagKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TagKey(<redacted>)")
    }
}

impl NodeKey {
    /// The link's static X25519 secret (rule 2).
    pub fn x25519_secret(&self) -> X25519Secret {
        X25519Secret(self.0.to_scalar_bytes())
    }

    /// The `tag_key` this node shares with `peer` (rule 11).
    ///
    /// # Errors
    ///
    /// [`KeyError::InvalidLinkKey`] when `peer` is not valid on the link (rule 4);
    /// [`KeyError::NotContributory`] when the Diffie-Hellman is all zero (rule 5).
    pub fn tag_key(&self, peer: &NodeId) -> Result<TagKey, KeyError> {
        let public = MontgomeryPoint(peer.x25519_public()?);
        // Secret temporaries are wiped when they go out of scope. `mul_clamped` takes the
        // scalar by value; that copy is the dalek crate's to keep.
        let scalar = Zeroizing::new(self.0.to_scalar_bytes());
        let dh = Zeroizing::new(public.mul_clamped(*scalar).to_bytes());
        if !contributory(&dh) {
            return Err(KeyError::NotContributory);
        }
        let mut hash = Blake2s256::new();
        Digest::update(&mut hash, TAG_KEY_LABEL);
        Digest::update(&mut hash, dh.as_slice());
        let mut out: [u8; 32] = hash.finalize().into();
        let key = TagKey(out);
        out.zeroize();
        Ok(key)
    }
}

impl NodeId {
    /// The link's static X25519 public key of this node (rule 2): the Montgomery form of the
    /// NodeId.
    ///
    /// # Errors
    ///
    /// [`KeyError::InvalidLinkKey`] unless the encoding is canonical, the point is not of
    /// small order and it is torsion-free (rule 4).
    pub fn x25519_public(&self) -> Result<[u8; X25519_LEN], KeyError> {
        // Never fails: a NodeId is built only from bytes that decompress.
        let key = VerifyingKey::from_bytes(&self.0).map_err(|_| KeyError::InvalidLinkKey)?;
        let point = key.to_edwards();
        // Decompression reduces `y` modulo p and accepts `x = 0` with the sign bit set, so
        // canonical means: compressing the point gives the same bytes.
        let canonical = point.compress().to_bytes() == self.0;
        if !canonical || point.is_small_order() || !point.is_torsion_free() {
            return Err(KeyError::InvalidLinkKey);
        }
        Ok(key.to_montgomery().to_bytes())
    }
}

/// Whether a Diffie-Hellman result is not all zero (rule 5).
fn contributory(dh: &[u8; 32]) -> bool {
    // Constant time: no early exit on the first non-zero byte.
    !bool::from(dh.ct_eq(&[0; 32]))
}

#[cfg(test)]
mod tests;
