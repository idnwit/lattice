//! The endpoint's keys and seeds (12-node.md, rules 15 and 24).

use lattice_key::NodeKey;
use quinn_proto::crypto::{CryptoError, HmacKey};
use quinn_proto::{
    ConnectionId, ConnectionIdGenerator, EndpointConfig, HashedConnectionIdGenerator,
};
use std::sync::Arc;
use std::time::Duration;

/// blake3 `derive_key` context of the stateless reset key (rule 15).
const RESET_CONTEXT: &str = "lattice/1 quic stateless reset";

/// blake3 `derive_key` context of the connection ID key (rule 24).
const CID_CONTEXT: &str = "lattice/1 quic connection id";

/// Length of a connection ID from [`SeededCids`]; quinn-proto's default length.
const CID_LEN: usize = 8;

/// Seeds for every random source `Node` controls. Tests pass fixed ones; production
/// passes none and quinn-proto seeds from OS entropy (rule 24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seeds {
    /// quinn-proto's endpoint RNG (`EndpointConfig::rng_seed`).
    pub(crate) rng: [u8; 32],
    /// The connection ID generator factory.
    pub(crate) cids: [u8; 32],
    /// The `LinkCore`'s draws: boot id, ephemerals, indexes, `REGISTER` and probe nonces
    /// (16-link-handshake.md, rule 7).
    pub(crate) link: [u8; 32],
}

/// The endpoint config: a reset key derived from the node key, and with `seeds` a seeded
/// RNG and connection ID generator. Without, quinn-proto's hashed generator under a key
/// derived from the node key (rule 24).
pub(crate) fn endpoint_config(key: &NodeKey, seeds: Option<Seeds>) -> EndpointConfig {
    let mut cfg = EndpointConfig::new(Arc::new(ResetKey::derive(key)));
    let cid_key = cid_key(key);
    cfg.cid_generator(move || Box::new(HashedConnectionIdGenerator::from_key(cid_key)));
    // The socket demuxes relay and QUIC by the first byte (RFC 7983; 01-transport.md, Paths
    // rule 1): a peer must never clear the QUIC bit of a packet to us (RFC 9287).
    cfg.grease_quic_bit(false);
    if let Some(seeds) = seeds {
        cfg.rng_seed(Some(seeds.rng));
        let cids = seeds.cids;
        cfg.cid_generator(move || Box::new(SeededCids::new(cids)));
    }
    cfg
}

/// The key of quinn-proto's hashed connection IDs, stable per node key (rule 24). Its
/// `validate` drops a short-header packet whose ID another key made. With a random key a
/// restarted node would drop its peers' old packets instead of resetting them (rule 15).
fn cid_key(key: &NodeKey) -> u64 {
    let sig = key.sign(CID_CONTEXT.as_bytes()).to_bytes();
    let derived = blake3::derive_key(CID_CONTEXT, &sig);
    let mut head = [0u8; 8];
    for (out, b) in head.iter_mut().zip(derived) {
        *out = b;
    }
    u64::from_le_bytes(head)
}

/// The stateless reset HMAC key, stable per node key (rule 15): a restarted node resets
/// its peers' old connections at once. The key material is the node's ed25519 signature
/// over the context, which only the key holder can make and which never changes
/// (ed25519 signing is deterministic).
pub(crate) struct ResetKey([u8; 32]);

impl ResetKey {
    fn derive(key: &NodeKey) -> Self {
        let sig = key.sign(RESET_CONTEXT.as_bytes()).to_bytes();
        Self(blake3::derive_key(RESET_CONTEXT, &sig))
    }
}

impl HmacKey for ResetKey {
    fn sign(&self, data: &[u8], signature_out: &mut [u8]) {
        let mac = blake3::keyed_hash(&self.0, data);
        for (out, b) in signature_out.iter_mut().zip(mac.as_bytes()) {
            *out = *b;
        }
    }

    fn signature_len(&self) -> usize {
        blake3::OUT_LEN
    }

    fn verify(&self, data: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
        let sig = <[u8; blake3::OUT_LEN]>::try_from(signature).map_err(|_| CryptoError)?;
        // `blake3::Hash` compares in constant time.
        match blake3::keyed_hash(&self.0, data) == blake3::Hash::from(sig) {
            true => Ok(()),
            false => Err(CryptoError),
        }
    }
}

/// Connection IDs from a seed: `blake3::keyed_hash(seed, counter)`. quinn-proto's own
/// generators call `rand::rng()` (rule 24).
struct SeededCids {
    seed: [u8; 32],
    next: u64,
}

impl SeededCids {
    fn new(seed: [u8; 32]) -> Self {
        Self { seed, next: 0 }
    }
}

impl ConnectionIdGenerator for SeededCids {
    fn generate_cid(&mut self) -> ConnectionId {
        let hash = blake3::keyed_hash(&self.seed, &self.next.to_le_bytes());
        self.next = self.next.wrapping_add(1);
        let (cid, _) = hash.as_bytes().split_at(CID_LEN);
        ConnectionId::new(cid)
    }

    fn cid_len(&self) -> usize {
        CID_LEN
    }

    fn cid_lifetime(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::SecretKeyBytes;

    fn key(seed: u8) -> NodeKey {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
    }

    #[test]
    fn the_reset_key_is_stable_per_node_key() {
        let (a, b, c) = (
            ResetKey::derive(&key(1)),
            ResetKey::derive(&key(1)),
            ResetKey::derive(&key(2)),
        );
        let mut sig = [0u8; 32];
        a.sign(b"cid", &mut sig);
        assert!(b.verify(b"cid", &sig).is_ok());
        assert!(c.verify(b"cid", &sig).is_err());
        assert!(a.verify(b"other", &sig).is_err());
    }

    /// Rule 15 needs it: a restarted node must accept its old IDs to reset them.
    #[test]
    fn production_cids_validate_across_a_restart() {
        let before = HashedConnectionIdGenerator::from_key(cid_key(&key(1))).generate_cid();
        let after = HashedConnectionIdGenerator::from_key(cid_key(&key(1)));
        let other = HashedConnectionIdGenerator::from_key(cid_key(&key(2)));
        assert!(after.validate(&before).is_ok());
        assert!(other.validate(&before).is_err());
    }

    #[test]
    fn seeded_cids_repeat_per_seed() {
        let gen_all = |seed| {
            let mut g = SeededCids::new(seed);
            (0..3).map(|_| g.generate_cid()).collect::<Vec<_>>()
        };
        assert_eq!(gen_all([1; 32]), gen_all([1; 32]));
        assert_ne!(gen_all([1; 32]), gen_all([2; 32]));
    }
}
