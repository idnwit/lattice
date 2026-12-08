//! The endpoint's keys and seeds (12-node.md, rules 15 and 24).

use lattice_key::NodeKey;
use lattice_transport::TransportError;
use quinn_proto::crypto::{CryptoError, HmacKey};
use quinn_proto::{ConnectionId, ConnectionIdGenerator, EndpointConfig, InvalidCid};
use std::sync::Arc;
use std::time::Duration;

/// blake3 `derive_key` context of the stateless reset key (rule 15).
const RESET_CONTEXT: &str = "lattice/1 quic stateless reset";

/// blake3 `derive_key` context of the connection ID key (rule 24).
const CID_CONTEXT: &str = "lattice/1 quic connection id";

/// Length of a connection ID from [`KeyedCids`]: a nonce and its tag (rule 24).
const CID_LEN: usize = NONCE_LEN + TAG_LEN;
/// Unpredictable bytes of a connection ID.
const NONCE_LEN: usize = 12;
/// The keyed tag that lets a restarted node know its own connection IDs.
const TAG_LEN: usize = 4;

/// Seeds for every random source `Node` controls. Tests pass fixed ones; production
/// passes none and draws them from OS entropy (rule 24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seeds {
    /// quinn-proto's endpoint RNG (`EndpointConfig::rng_seed`).
    pub(crate) rng: [u8; 32],
    /// The connection ID nonces.
    pub(crate) cids: [u8; 32],
    /// The `LinkCore`'s draws: boot id, ephemerals, indexes, `REGISTER` and probe nonces
    /// (16-link-handshake.md, rule 7).
    pub(crate) link: [u8; 32],
}

/// The endpoint config: a reset key and a connection ID key derived from the node key.
/// With `seeds`, a seeded RNG and nonce seed; without, the nonce seed comes from the OS.
///
/// # Errors
///
/// [`TransportError::Io`] when the OS gives no randomness for the nonce seed.
pub(crate) fn endpoint_config(
    key: &NodeKey,
    seeds: Option<Seeds>,
) -> Result<EndpointConfig, TransportError> {
    let mut cfg = EndpointConfig::new(Arc::new(ResetKey::derive(key)));
    // The socket demuxes relay and QUIC by the first byte (RFC 7983; 01-transport.md, Paths
    // rule 1): a peer must never clear the QUIC bit of a packet to us (RFC 9287).
    cfg.grease_quic_bit(false);
    let nonces = match seeds {
        Some(seeds) => {
            cfg.rng_seed(Some(seeds.rng));
            seeds.cids
        }
        None => {
            let mut seed = [0u8; 32];
            if !crate::tls::fill_random(&mut seed) {
                return Err(TransportError::Io(
                    "no randomness for connection IDs".into(),
                ));
            }
            seed
        }
    };
    let cid_key = cid_key(key);
    cfg.cid_generator(move || Box::new(KeyedCids::new(cid_key, nonces)));
    Ok(cfg)
}

/// The connection ID key, stable per node key (rule 24): a restarted node still knows its
/// old IDs and resets them (rule 15). Its material is the node's ed25519 signature over
/// the context, which only the key holder can make.
fn cid_key(key: &NodeKey) -> [u8; 32] {
    let sig = key.sign(CID_CONTEXT.as_bytes()).to_bytes();
    blake3::derive_key(CID_CONTEXT, &sig)
}

/// Connection IDs of 16 bytes (rule 24): a 12-byte nonce, `blake3::keyed_hash(nonces,
/// counter)`, then a 4-byte tag, `blake3::keyed_hash(key, nonce)`. The nonce seed is fresh
/// per process, so IDs neither repeat nor link across restarts; the tag key is stable, so
/// `validate` accepts the IDs of an earlier run and refuses others in constant time.
struct KeyedCids {
    key: [u8; 32],
    nonces: [u8; 32],
    next: u64,
}

impl KeyedCids {
    fn new(key: [u8; 32], nonces: [u8; 32]) -> Self {
        Self {
            key,
            nonces,
            next: 0,
        }
    }

    fn tag(&self, nonce: &[u8]) -> [u8; TAG_LEN] {
        let mut tag = [0u8; TAG_LEN];
        for (out, b) in tag
            .iter_mut()
            .zip(blake3::keyed_hash(&self.key, nonce).as_bytes())
        {
            *out = *b;
        }
        tag
    }
}

impl ConnectionIdGenerator for KeyedCids {
    fn generate_cid(&mut self) -> ConnectionId {
        let hash = blake3::keyed_hash(&self.nonces, &self.next.to_le_bytes());
        self.next = self.next.wrapping_add(1);
        let mut cid = [0u8; CID_LEN];
        let (nonce, tag) = cid.split_at_mut(NONCE_LEN);
        for (out, b) in nonce.iter_mut().zip(hash.as_bytes()) {
            *out = *b;
        }
        tag.copy_from_slice(&self.tag(nonce));
        ConnectionId::new(&cid)
    }

    fn validate(&self, cid: &ConnectionId) -> Result<(), InvalidCid> {
        if cid.len() != CID_LEN {
            return Err(InvalidCid);
        }
        let (nonce, tag) = cid.split_at(NONCE_LEN);
        // Constant time: every byte is compared, whatever the first difference.
        let diff = self
            .tag(nonce)
            .iter()
            .zip(tag)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b));
        match diff {
            0 => Ok(()),
            _ => Err(InvalidCid),
        }
    }

    fn cid_len(&self) -> usize {
        CID_LEN
    }

    fn cid_lifetime(&self) -> Option<Duration> {
        None
    }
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

    fn cids(seed: u8, nonces: u8) -> KeyedCids {
        KeyedCids::new(cid_key(&key(seed)), [nonces; 32])
    }

    /// Rule 15 needs it: a restarted node (a new nonce seed) validates its old IDs.
    #[test]
    fn old_cids_validate_across_a_restart() {
        let old = cids(1, 1).generate_cid();
        assert_eq!(old.len(), CID_LEN);
        assert!(cids(1, 2).validate(&old).is_ok());
    }

    /// Rule 24: another node's ID, a forged tag and a wrong length are refused.
    #[test]
    fn foreign_and_forged_cids_are_refused() {
        let ours = cids(1, 1);
        let theirs = cids(2, 1).generate_cid();
        assert!(ours.validate(&theirs).is_err(), "case=another key");
        let mut forged = [0u8; CID_LEN];
        forged.copy_from_slice(&cids(1, 3).generate_cid());
        forged[CID_LEN - 1] ^= 1;
        assert!(
            ours.validate(&ConnectionId::new(&forged)).is_err(),
            "case=forged tag"
        );
        let short = ConnectionId::new(&forged[..8]);
        assert!(ours.validate(&short).is_err(), "case=short");
    }

    /// Rule 24: IDs never repeat within a run, and differ between runs.
    #[test]
    fn cids_do_not_repeat() {
        let mut run = cids(1, 1);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..100_000 {
            assert!(seen.insert(run.generate_cid().to_vec()));
        }
        let mut other = cids(1, 2);
        assert!(!seen.contains(&other.generate_cid().to_vec()));
    }

    #[test]
    fn seeded_cids_repeat_per_seed() {
        let gen_all = |nonces| {
            let mut g = cids(1, nonces);
            (0..3).map(|_| g.generate_cid()).collect::<Vec<_>>()
        };
        assert_eq!(gen_all(1), gen_all(1));
        assert_ne!(gen_all(1), gen_all(2));
    }
}
