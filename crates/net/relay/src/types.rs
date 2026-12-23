use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;

/// Registration cadence of a worker (CX-17).
pub const RELAY_KEEPALIVE: Duration = Duration::from_secs(10);
/// Repeat of an unanswered registration (CX-17).
pub const RELAY_REGISTER_RETRY: Duration = Duration::from_secs(1);
/// Registration lifetime without a valid register: three keepalives (RB-10).
pub const RELAY_REGISTRATION_TTL: Duration = Duration::from_secs(30);
/// How long a nonce stays valid at most (CX-50): the current and the previous epoch.
pub const RELAY_CHALLENGE_TTL: Duration = Duration::from_secs(60);
/// How long after its last datagram a client still receives from a worker (CX-73).
pub const RELAY_FLOW_TTL: Duration = Duration::from_secs(30);
/// Exact relay challenge nonce length in bytes (`RELAY_NONCE_BYTES`, CX-12).
pub const RELAY_NONCE_BYTES: usize = 32;
/// Exact ed25519 registration signature length (`RELAY_SIGNATURE_BYTES`).
pub const RELAY_SIGNATURE_BYTES: usize = 64;
/// Exact worker tag length: the first bytes of the `peer_id` (CX-70).
pub const RELAY_TAG_BYTES: usize = 16;
/// Default payload budget of one forward.
pub const DEFAULT_MAX_PAYLOAD_BYTES: usize = 64 * 1024;
/// Default maximum number of live registrations (CX-77).
pub const DEFAULT_MAX_REGISTRATIONS: usize = 1_024;
/// Default maximum number of live registrations per source IP (CX-77).
pub const DEFAULT_MAX_REGISTRATIONS_PER_IP: usize = 32;
/// Default maximum number of remembered clients per worker (CX-76).
pub const DEFAULT_MAX_CLIENTS: usize = 64;

/// The first [`RELAY_TAG_BYTES`] bytes of a worker's `peer_id` (CX-70).
pub type WorkerTag = [u8; RELAY_TAG_BYTES];

/// The worker tag of one peer identity encoding; a short encoding is zero padded.
#[must_use]
pub fn worker_tag(peer: &[u8]) -> WorkerTag {
    let mut tag = [0; RELAY_TAG_BYTES];
    for (slot, byte) in tag.iter_mut().zip(peer) {
        *slot = *byte;
    }
    tag
}

/// Peer identity capability required by the relay protocol.
///
/// Implementors must expose one canonical byte encoding and accept exactly the
/// byte encodings they produce. The wire codec length-prefixes those bytes, so
/// implementations may use fixed-length or variable-length identities.
pub trait RelayPeerId: AsRef<[u8]> + for<'a> TryFrom<&'a [u8]> + Clone + Ord + 'static {}

impl<T> RelayPeerId for T where T: AsRef<[u8]> + for<'a> TryFrom<&'a [u8]> + Clone + Ord + 'static {}

/// A verification decision for one relay connect proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyDecision {
    /// The signature proves ownership of the claimed peer identity.
    Accept,
    /// The proof is invalid under the verifier's cryptographic policy.
    Reject,
}

/// Crypto-policy boundary used before a relay registration is installed.
///
/// Contract: implementations verify that `signature` is a valid ed25519
/// signature over the exact preimage `b"lattice/1 relay-connect"` followed by
/// `nonce` (CX-12), under the public key encoded by `peer`. This crate is
/// crypto-agnostic on purpose: the wire carries only the nonce and the
/// signature, so the proof's domain-separation format is part of the
/// cryptographic proof system, not of relay framing. The single owner of the
/// domain string is the crypto implementation (see
/// `lattice-link-crypto`'s relay-proof helpers); the verifier boundary
/// therefore takes the nonce, not a preformatted message, and never sees a
/// caller-assembled preimage it would have to trust.
///
/// Implementations must be deterministic and must not perform I/O inside the
/// server engine.
pub trait RelayVerifier<P> {
    /// Returns whether the connect proof establishes ownership of `peer`.
    fn verify_connect(
        &mut self,
        peer: &P,
        nonce: &[u8; RELAY_NONCE_BYTES],
        signature: &[u8; RELAY_SIGNATURE_BYTES],
    ) -> VerifyDecision;
}

impl<P, F> RelayVerifier<P> for F
where
    F: FnMut(&P, &[u8; RELAY_NONCE_BYTES], &[u8; RELAY_SIGNATURE_BYTES]) -> VerifyDecision,
{
    fn verify_connect(
        &mut self,
        peer: &P,
        nonce: &[u8; RELAY_NONCE_BYTES],
        signature: &[u8; RELAY_SIGNATURE_BYTES],
    ) -> VerifyDecision {
        self(peer, nonce, signature)
    }
}

/// Keyed MAC the server derives challenge nonces from (CX-50).
///
/// The sans-IO engine owns neither cryptography nor randomness: the composition
/// injects a MAC keyed with a fresh boot secret. It must be unforgeable without
/// that secret and deterministic for one secret.
pub trait NonceMac {
    /// The MAC of `data` under the injected secret.
    fn mac(&mut self, data: &[u8]) -> [u8; RELAY_NONCE_BYTES];
}

impl<F> NonceMac for F
where
    F: FnMut(&[u8]) -> [u8; RELAY_NONCE_BYTES],
{
    fn mac(&mut self, data: &[u8]) -> [u8; RELAY_NONCE_BYTES] {
        self(data)
    }
}

/// Signing boundary the worker uses to answer registration challenges.
///
/// The engine owns neither secret keys nor cryptographic knowledge: the caller
/// injects one signer at construction, and the engine invokes it with the
/// relay-issued nonce each time a challenge arrives. Implementations sign the
/// exact CX-12 preimage (`b"lattice/1 relay-connect"` followed by the nonce);
/// `lattice-link-crypto`'s `sign_relay_proof` is the production
/// implementation.
pub trait RelaySigner {
    /// Signs the relay connect proof for `nonce`.
    fn sign_nonce(&mut self, nonce: &[u8; RELAY_NONCE_BYTES]) -> [u8; RELAY_SIGNATURE_BYTES];
}

impl<F> RelaySigner for F
where
    F: FnMut(&[u8; RELAY_NONCE_BYTES]) -> [u8; RELAY_SIGNATURE_BYTES],
{
    fn sign_nonce(&mut self, nonce: &[u8; RELAY_NONCE_BYTES]) -> [u8; RELAY_SIGNATURE_BYTES] {
        self(nonce)
    }
}

/// Type-erased signer closure shape owned by [`BoxedRelaySigner`].
type DynSignFn = dyn FnMut(&[u8; RELAY_NONCE_BYTES]) -> [u8; RELAY_SIGNATURE_BYTES] + Send;

/// Owned boxed signer with a redacted `Debug`.
///
/// Plain `Box<dyn FnMut>` already satisfies [`RelaySigner`] through the
/// closure blanket impl; this wrapper exists for engines that derive or
/// expose `Debug`, so secret-key-holding closures never leak into logs.
pub struct BoxedRelaySigner(Box<DynSignFn>);

impl BoxedRelaySigner {
    /// Boxes `signer`.
    #[must_use]
    pub fn new<S>(signer: S) -> Self
    where
        S: FnMut(&[u8; RELAY_NONCE_BYTES]) -> [u8; RELAY_SIGNATURE_BYTES] + Send + 'static,
    {
        Self(Box::new(signer))
    }
}

impl std::fmt::Debug for BoxedRelaySigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BoxedRelaySigner(<redacted>)")
    }
}

impl RelaySigner for BoxedRelaySigner {
    fn sign_nonce(&mut self, nonce: &[u8; RELAY_NONCE_BYTES]) -> [u8; RELAY_SIGNATURE_BYTES] {
        (self.0)(nonce)
    }
}

/// Server protocol budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayServerConfig {
    /// Maximum number of live registrations.
    pub max_registrations: usize,
    /// Maximum number of live registrations per source IP.
    pub max_registrations_per_ip: usize,
    /// Maximum number of remembered clients per worker.
    pub max_clients: usize,
    /// Maximum payload bytes copied through one forward.
    pub max_payload_bytes: usize,
    /// Registration lifetime, renewed by each valid register.
    pub registration_ttl: Duration,
    /// How long after its last datagram a client still receives from a worker.
    pub flow_ttl: Duration,
    /// Longest validity of one challenge nonce.
    pub challenge_ttl: Duration,
}

impl Default for RelayServerConfig {
    fn default() -> Self {
        Self {
            max_registrations: DEFAULT_MAX_REGISTRATIONS,
            max_registrations_per_ip: DEFAULT_MAX_REGISTRATIONS_PER_IP,
            max_clients: DEFAULT_MAX_CLIENTS,
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            registration_ttl: RELAY_REGISTRATION_TTL,
            flow_ttl: RELAY_FLOW_TTL,
            challenge_ttl: RELAY_CHALLENGE_TTL,
        }
    }
}

/// One outbound relay datagram action for a caller-owned transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayTransmit {
    to: SocketAddr,
    bytes: Bytes,
}

impl RelayTransmit {
    /// Creates a datagram action for `to`.
    #[must_use]
    pub fn new(to: SocketAddr, bytes: Bytes) -> Self {
        Self { to, bytes }
    }

    /// Destination endpoint.
    #[must_use]
    pub fn to(&self) -> SocketAddr {
        self.to
    }

    /// Datagram bytes.
    #[must_use]
    pub fn bytes(&self) -> &Bytes {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transmit_exposes_endpoint_and_bytes() {
        let to: SocketAddr = "127.0.0.1:7400".parse().unwrap();
        let action = RelayTransmit::new(to, Bytes::from_static(b"x"));
        assert_eq!(action.to(), to, "case=to");
        assert_eq!(action.bytes().as_ref(), b"x", "case=bytes");
    }

    #[test]
    fn fixed_size_arrays_are_relay_peer_ids() {
        fn assert_peer<T: RelayPeerId>() {}
        assert_peer::<[u8; 32]>();
    }

    #[test]
    fn the_worker_tag_is_the_first_sixteen_bytes() {
        let mut peer = [0u8; 32];
        for (index, byte) in peer.iter_mut().enumerate() {
            *byte = index as u8;
        }
        assert_eq!(worker_tag(&peer), peer[..16], "case=cx_70");
    }

    #[test]
    fn registration_outlives_two_lost_registers() {
        assert!(RELAY_REGISTRATION_TTL >= RELAY_KEEPALIVE * 3, "case=rb_10");
        assert_eq!(RELAY_KEEPALIVE, Duration::from_secs(10), "case=keepalive");
        assert_eq!(RELAY_REGISTER_RETRY, Duration::from_secs(1), "case=retry");
        assert_eq!(RELAY_FLOW_TTL, Duration::from_secs(30), "case=flow_ttl");
    }
}
