use lattice_link_contract::NodeId;
use lattice_reliable_contract::ReliableError;
use quinn_proto::crypto::{CryptoError, HmacKey};
use quinn_proto::{
    ConnectionId, ConnectionIdGenerator, EndpointConfig, IdleTimeout, InvalidCid, TransportConfig,
    VarInt,
};
use rand::Rng;
use std::sync::Arc;
use std::time::Duration;

/// TLS application protocol of Lattice QUIC.
pub const ALPN: &[u8] = b"lattice/1";
/// Server name placeholder. Authentication is the pinned raw key, never DNS/SNI.
pub(crate) const SERVER_NAME: &str = "lattice";
/// Longest a connection establishment may take.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Cadence for redialing a peer whose established connection dropped.
pub const REDIAL_INTERVAL: Duration = Duration::from_secs(1);
/// QUIC keep-alive cadence.
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5);
/// QUIC idle timeout.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// Maximum concurrent bidirectional streams per connection.
pub const MAX_STREAMS: u64 = 128;
/// Bounded command channel capacity.
pub(crate) const COMMAND_CAPACITY: usize = 64;

/// Per-stream QUIC receive window. The contract exposes bidirectional streams
/// only; 64 KiB leaves the 32 KiB real-link payload test comfortable headroom
/// while capping one stream's receive buffering.
pub(crate) const STREAM_RECEIVE_WINDOW: u64 = 64 * 1024;
/// Connection-wide QUIC receive window across all streams. Bounds total receive
/// buffering per connection to 1 MiB regardless of stream count.
pub(crate) const CONNECTION_RECEIVE_WINDOW: u64 = 1024 * 1024;
/// Maximum live connection states attributed to one peer. Two are required so
/// simultaneous dial can hold one outbound and one inbound handshake per peer;
/// further inbound handshakes are dropped.
pub(crate) const MAX_LIVE_CONNS_PER_PEER: usize = 2;
/// Maximum connection states endpoint-wide. Lattice nodes dial a bounded set of
/// known peers, so 64 distinct simultaneous peers far exceeds real fan-out and
/// caps worst-case QUIC receive buffering near 64 MiB.
pub(crate) const MAX_CONNECTION_STATES: usize = 64;

// Compile-time window invariants: the 32 KiB real-link payload fits one stream
// window, and the connection window never undercuts a stream window.
const _: () = assert!(
    STREAM_RECEIVE_WINDOW > 32 * 1024,
    "stream receive window must fit the real-link payload test"
);
const _: () = assert!(
    CONNECTION_RECEIVE_WINDOW >= STREAM_RECEIVE_WINDOW,
    "connection receive window must cover the stream receive window"
);

const RESET_CONTEXT: &str = "lattice/1 quic stateless reset";
const CID_CONTEXT: &str = "lattice/1 quic connection id";
const CID_NONCE_LEN: usize = 12;
const CID_TAG_LEN: usize = 4;
const CID_LEN: usize = CID_NONCE_LEN + CID_TAG_LEN;

/// A signing function over the local node secret key.
///
/// The closure signs exactly the bytes passed to it. Composition normally uses
/// `NodeKey::sign`; keeping this a function prevents this implementation crate
/// from depending on the Noise crypto implementation brick.
pub type SignFn = Arc<dyn Fn(&[u8]) -> [u8; 64] + Send + Sync>;

/// Local QUIC identity: a node public key plus its ed25519 signing function.
#[derive(Clone)]
pub struct QuicIdentity {
    node: NodeId,
    sign: SignFn,
}

impl std::fmt::Debug for QuicIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuicIdentity")
            .field("node", &self.node)
            .finish_non_exhaustive()
    }
}

impl QuicIdentity {
    /// Creates an identity from its public node id and raw ed25519 signer.
    #[must_use]
    pub fn new(node: NodeId, sign: SignFn) -> Self {
        Self { node, sign }
    }

    /// Public node identity.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }

    /// Signs `message` with the node secret key held by the composition root.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        (self.sign)(message)
    }
}

/// Endpoint-wide configuration required by the reliable specification.
pub(crate) fn endpoint_config(identity: &QuicIdentity) -> Result<EndpointConfig, ReliableError> {
    validate_signer(identity)?;
    let mut config = EndpointConfig::new(Arc::new(ResetKey::derive(identity)));
    config.grease_quic_bit(false);
    let cid_key = cid_key(identity);
    config.cid_generator(move || Box::new(KeyedCids::random(cid_key)));
    config
        .max_udp_payload_size(lattice_link_contract::MAX_DATAGRAM as u16)
        .map_err(|error| ReliableError::Io(error.to_string()))?;
    Ok(config)
}

fn validate_signer(identity: &QuicIdentity) -> Result<(), ReliableError> {
    // Verification goes through the identity-owned boundary: the CX-44
    // connectivity validity rule applies first, then strict ed25519 — a node id
    // that is invalid for connectivity never becomes a QUIC identity, even when
    // raw ed25519 point parsing alone would accept its encoding.
    let signature = identity.sign(RESET_CONTEXT.as_bytes());
    if lattice_identity::verify_signature(&identity.node(), RESET_CONTEXT.as_bytes(), &signature) {
        Ok(())
    } else {
        Err(ReliableError::Auth)
    }
}

fn cid_key(identity: &QuicIdentity) -> [u8; 32] {
    let signature = identity.sign(CID_CONTEXT.as_bytes());
    blake3::derive_key(CID_CONTEXT, &signature)
}

/// Connection transport configuration: fixed connectivity MTU, no PMTUD.
pub(crate) fn transport_config() -> Result<Arc<TransportConfig>, ReliableError> {
    let idle = IdleTimeout::try_from(IDLE_TIMEOUT)
        .map_err(|error| ReliableError::Io(error.to_string()))?;
    let mut config = TransportConfig::default();
    config.keep_alive_interval(Some(KEEPALIVE_INTERVAL));
    config.max_idle_timeout(Some(idle));
    let mtu = lattice_link_contract::MAX_DATAGRAM as u16;
    config.initial_mtu(mtu);
    config.min_mtu(mtu);
    config.mtu_discovery_config(None);
    config.enable_segmentation_offload(false);
    config.max_concurrent_bidi_streams(VarInt::from_u64(MAX_STREAMS).unwrap_or(VarInt::MAX));
    // The reliable contract exposes bidirectional streams only: unidirectional
    // streams are never usable, so none are accepted or opened.
    config.max_concurrent_uni_streams(VarInt::from_u32(0));
    config.stream_receive_window(VarInt::from_u64(STREAM_RECEIVE_WINDOW).unwrap_or(VarInt::MAX));
    config.receive_window(VarInt::from_u64(CONNECTION_RECEIVE_WINDOW).unwrap_or(VarInt::MAX));
    Ok(Arc::new(config))
}

/// Connection IDs with a process-random nonce and a keyed tag.
///
/// The nonce stream is fresh per process, so restarts do not reuse or link IDs.
/// The tag key is stable per node key, so a restarted endpoint still recognizes
/// its old connection IDs enough to send a stateless reset for them.
struct KeyedCids {
    key: [u8; 32],
    nonces: [u8; 32],
    next: u64,
}

impl KeyedCids {
    fn random(key: [u8; 32]) -> Self {
        let mut nonces = [0; 32];
        rand::rng().fill_bytes(&mut nonces);
        Self::with_nonces(key, nonces)
    }

    fn with_nonces(key: [u8; 32], nonces: [u8; 32]) -> Self {
        Self {
            key,
            nonces,
            next: 0,
        }
    }

    fn tag(&self, nonce: &[u8]) -> [u8; CID_TAG_LEN] {
        let hash = blake3::keyed_hash(&self.key, nonce);
        let mut tag = [0; CID_TAG_LEN];
        tag.copy_from_slice(&hash.as_bytes()[..CID_TAG_LEN]);
        tag
    }
}

impl ConnectionIdGenerator for KeyedCids {
    fn generate_cid(&mut self) -> ConnectionId {
        let hash = blake3::keyed_hash(&self.nonces, &self.next.to_le_bytes());
        self.next = self.next.wrapping_add(1);
        let mut cid = [0; CID_LEN];
        let (nonce, tag) = cid.split_at_mut(CID_NONCE_LEN);
        nonce.copy_from_slice(&hash.as_bytes()[..CID_NONCE_LEN]);
        tag.copy_from_slice(&self.tag(nonce));
        ConnectionId::new(&cid)
    }

    fn validate(&self, cid: &ConnectionId) -> Result<(), InvalidCid> {
        if cid.len() != CID_LEN {
            return Err(InvalidCid);
        }
        let (nonce, tag) = cid.split_at(CID_NONCE_LEN);
        let difference = self
            .tag(nonce)
            .iter()
            .zip(tag)
            .fold(0_u8, |acc, (expected, actual)| acc | (expected ^ actual));
        if difference == 0 {
            Ok(())
        } else {
            Err(InvalidCid)
        }
    }

    fn cid_len(&self) -> usize {
        CID_LEN
    }

    fn cid_lifetime(&self) -> Option<Duration> {
        None
    }
}

/// Stateless-reset HMAC key derived from the node key's signature of a fixed context.
struct ResetKey([u8; 32]);

impl ResetKey {
    fn derive(identity: &QuicIdentity) -> Self {
        let signature = identity.sign(RESET_CONTEXT.as_bytes());
        Self(blake3::derive_key(RESET_CONTEXT, &signature))
    }
}

impl HmacKey for ResetKey {
    fn sign(&self, data: &[u8], signature_out: &mut [u8]) {
        let mac = blake3::keyed_hash(&self.0, data);
        for (out, byte) in signature_out.iter_mut().zip(mac.as_bytes()) {
            *out = *byte;
        }
    }

    fn signature_len(&self) -> usize {
        blake3::OUT_LEN
    }

    fn verify(&self, data: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
        let signature = <[u8; blake3::OUT_LEN]>::try_from(signature).map_err(|_| CryptoError)?;
        if blake3::keyed_hash(&self.0, data) == blake3::Hash::from(signature) {
            Ok(())
        } else {
            Err(CryptoError)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(seed: u8) -> QuicIdentity {
        use ed25519_dalek::{Signer as _, SigningKey};
        let key = SigningKey::from_bytes(&[seed; 32]);
        let node = NodeId::from_bytes(key.verifying_key().to_bytes());
        QuicIdentity::new(node, Arc::new(move |msg| key.sign(msg).to_bytes()))
    }

    #[test]
    fn endpoint_config_builds_with_datagram_budget() {
        assert!(endpoint_config(&identity(1)).is_ok(), "case=builds");
    }

    #[test]
    fn transport_config_disables_uni_streams_and_bounds_flow_control() {
        let config = transport_config().expect("config");
        let debug = format!("{config:?}");
        assert!(
            debug.contains("max_concurrent_uni_streams: 0"),
            "case=uni_streams_disabled"
        );
        assert!(
            debug.contains(&format!("stream_receive_window: {STREAM_RECEIVE_WINDOW}")),
            "case=stream_window"
        );
        assert!(
            debug.contains(&format!("receive_window: {CONNECTION_RECEIVE_WINDOW}")),
            "case=connection_window"
        );
    }

    /// A CX-44-invalid node id never becomes a QUIC identity, even when raw
    /// ed25519 parsing — and even the non-strict verification equation — would
    /// accept it. The small-order identity point (y = 1) parses as a key, and
    /// with A being the group identity the equation `[S]B = R + [k]A` holds for
    /// `S = 1`, `R = B` regardless of the message, so only the CX-44 validity
    /// rule inside the identity-owned boundary rejects it.
    #[test]
    fn endpoint_config_rejects_a_cx44_invalid_identity() {
        use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
        // The ed25519 basepoint compressed: R = B.
        let basepoint: [u8; 32] = [
            0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
            0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
            0x66, 0x66, 0x66, 0x66,
        ];
        let mut forged = [0u8; 64];
        forged[..32].copy_from_slice(&basepoint);
        forged[32] = 1; // S = 1
        let mut small_order = [0u8; 32];
        small_order[0] = 1; // the identity point, y = 1
        // Raw ed25519 parsing accepts the encoding, and the non-strict
        // verification equation accepts the forged signature for any message.
        let verifying = VerifyingKey::from_bytes(&small_order).expect("parses as ed25519");
        assert!(
            verifying
                .verify(RESET_CONTEXT.as_bytes(), &Signature::from_bytes(&forged))
                .is_ok(),
            "case=non-strict equation holds"
        );
        let weak = NodeId::from_bytes(small_order);
        let identity = QuicIdentity::new(weak, Arc::new(move |_msg| forged));
        assert_eq!(
            endpoint_config(&identity).err(),
            Some(ReliableError::Auth),
            "case=cx44 invalid rejected"
        );
    }

    #[test]
    fn endpoint_config_rejects_a_mismatched_signer() {
        use ed25519_dalek::{Signer as _, SigningKey};
        let right = SigningKey::from_bytes(&[8; 32]);
        let wrong = SigningKey::from_bytes(&[9; 32]);
        let node = NodeId::from_bytes(right.verifying_key().to_bytes());
        let bad = QuicIdentity::new(node, Arc::new(move |msg| wrong.sign(msg).to_bytes()));
        assert_eq!(
            endpoint_config(&bad).err(),
            Some(ReliableError::Auth),
            "case=mismatched_signer"
        );
    }

    #[test]
    fn keyed_connection_ids_validate_across_generator_restarts() {
        let key = cid_key(&identity(1));
        let mut before = KeyedCids::with_nonces(key, [3; 32]);
        let after = KeyedCids::with_nonces(key, [4; 32]);
        let cid = before.generate_cid();
        assert_eq!(cid.len(), CID_LEN, "case=len");
        assert!(after.validate(&cid).is_ok(), "case=restart_validates");
        let mut wrong = cid.as_ref().to_vec();
        wrong[CID_LEN - 1] ^= 1;
        let wrong = ConnectionId::new(&wrong);
        assert!(after.validate(&wrong).is_err(), "case=wrong_tag");
    }

    #[test]
    fn reset_key_is_deterministic_per_identity() {
        let a = ResetKey::derive(&identity(1));
        let b = ResetKey::derive(&identity(1));
        let c = ResetKey::derive(&identity(2));
        let mut sig = [0; 32];
        a.sign(b"data", &mut sig);
        assert!(b.verify(b"data", &sig).is_ok(), "case=same");
        assert!(c.verify(b"data", &sig).is_err(), "case=other");
    }
}
