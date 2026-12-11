use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;

/// Relay registration refresh cadence (CX-17).
pub const RELAY_KEEPALIVE: Duration = Duration::from_secs(25);
/// Connect retransmission cadence while a connect reply is lost.
pub const RELAY_CONNECT_RETRY: Duration = Duration::from_secs(1);
/// Server registration expiry without refresh: three keepalive intervals.
pub const RELAY_REGISTRATION_TTL: Duration = Duration::from_secs(75);
/// Server pending-challenge lifetime (CX-50). One connect retry budget times
/// ten: long enough for lossy links, short enough to bound attacker state.
pub const RELAY_CHALLENGE_TTL: Duration = Duration::from_secs(10);
/// Exact relay challenge nonce length in bytes (`RELAY_NONCE_BYTES`, CX-12).
pub const RELAY_NONCE_BYTES: usize = 32;
/// Exact ed25519 connect-proof signature length (`RELAY_SIGNATURE_BYTES`).
pub const RELAY_SIGNATURE_BYTES: usize = 64;
/// Default payload budget of the relay engines.
pub const DEFAULT_MAX_PAYLOAD_BYTES: usize = 64 * 1024;
/// Default maximum number of live server registrations.
pub const DEFAULT_MAX_REGISTRATIONS: usize = 1_024;
/// Default maximum number of pending connect challenges (CX-50).
pub const DEFAULT_MAX_PENDING_CHALLENGES: usize = 1_024;
/// Default maximum number of peer discovery targets tracked by one client.
pub const DEFAULT_MAX_DISCOVERY_TARGETS: usize = 256;
/// Default retransmission cadence of one in-flight discovery request.
pub const RELAY_DISCOVERY_RETRY: Duration = Duration::from_secs(1);
/// Default maximum number of discovery retransmissions per request burst.
pub const DEFAULT_MAX_DISCOVERY_ATTEMPTS: usize = 4;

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

/// Zero-trust verifier used by [`crate::RelayServerEngine::new`].
///
/// It rejects every proof. Production composition must install a real verifier
/// with [`crate::RelayServerEngine::with_verifier`]; tests may install a mock.
#[derive(Debug, Default, Clone, Copy)]
pub struct RejectAllVerifier;

impl<P> RelayVerifier<P> for RejectAllVerifier {
    fn verify_connect(
        &mut self,
        _peer: &P,
        _nonce: &[u8; RELAY_NONCE_BYTES],
        _signature: &[u8; RELAY_SIGNATURE_BYTES],
    ) -> VerifyDecision {
        VerifyDecision::Reject
    }
}

/// Entropy boundary the server engine uses to mint challenge nonces.
///
/// The sans-IO engine never touches the OS: the caller injects randomness.
/// Production composition must fill from a CSPRNG; tests use deterministic
/// streams. Every fill must produce a fresh unpredictable nonce — the
/// challenge's single-use freshness (CX-12) depends on it.
pub trait NonceFill {
    /// Fills `out` with fresh random bytes.
    fn fill_nonce(&mut self, out: &mut [u8; RELAY_NONCE_BYTES]);
}

impl<F> NonceFill for F
where
    F: FnMut(&mut [u8; RELAY_NONCE_BYTES]),
{
    fn fill_nonce(&mut self, out: &mut [u8; RELAY_NONCE_BYTES]) {
        self(out)
    }
}

/// All-zero nonce fill paired with [`RejectAllVerifier`] in the zero-trust
/// default engine. Predictable nonces are irrelevant there because every
/// proof is rejected; never compose this fill with a real verifier.
#[derive(Debug, Default, Clone, Copy)]
pub struct ZeroNonceFill;

impl NonceFill for ZeroNonceFill {
    fn fill_nonce(&mut self, out: &mut [u8; RELAY_NONCE_BYTES]) {
        out.fill(0);
    }
}

/// Signing boundary the client engine uses to answer connect challenges.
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

/// Client protocol budgets and timing inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayClientConfig {
    /// Relay endpoint all client transmits are addressed to.
    pub relay: SocketAddr,
    /// Cadence of lightweight registration refreshes.
    pub keepalive: Duration,
    /// Cadence of connect retransmission while unacknowledged.
    pub connect_retry: Duration,
    /// Maximum number of discovery targets retained across reconnects.
    pub max_discovery_targets: usize,
    /// Maximum payload bytes this client will wrap in one forward request.
    pub max_payload_bytes: usize,
    /// Retransmission cadence of one in-flight discovery request.
    pub discovery_retry: Duration,
    /// Maximum number of discovery retransmissions per request burst before
    /// the target falls back to rediscovery-pending.
    pub max_discovery_attempts: usize,
}

impl RelayClientConfig {
    /// Creates configuration for `relay` using the protocol defaults.
    #[must_use]
    pub const fn new(relay: SocketAddr) -> Self {
        Self {
            relay,
            keepalive: RELAY_KEEPALIVE,
            connect_retry: RELAY_CONNECT_RETRY,
            max_discovery_targets: DEFAULT_MAX_DISCOVERY_TARGETS,
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            discovery_retry: RELAY_DISCOVERY_RETRY,
            max_discovery_attempts: DEFAULT_MAX_DISCOVERY_ATTEMPTS,
        }
    }
}

/// Server protocol budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayServerConfig {
    /// Maximum number of live registrations.
    pub max_registrations: usize,
    /// Maximum number of pending connect challenges (CX-50).
    pub max_pending_challenges: usize,
    /// Maximum payload bytes copied through one forward request.
    pub max_payload_bytes: usize,
    /// Registration lifetime extended by each valid refresh.
    pub registration_ttl: Duration,
    /// Pending-challenge lifetime (CX-50).
    pub challenge_ttl: Duration,
}

impl Default for RelayServerConfig {
    fn default() -> Self {
        Self {
            max_registrations: DEFAULT_MAX_REGISTRATIONS,
            max_pending_challenges: DEFAULT_MAX_PENDING_CHALLENGES,
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            registration_ttl: RELAY_REGISTRATION_TTL,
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
    fn reject_all_is_the_zero_trust_default_policy() {
        let mut verifier = RejectAllVerifier;
        assert_eq!(
            verifier.verify_connect(&[1; 32], &[0; 32], &[0; 64]),
            VerifyDecision::Reject,
            "case=reject"
        );
    }

    #[test]
    fn default_configs_are_composed_of_the_protocol_constants() {
        let server = RelayServerConfig::default();
        assert_eq!(
            server.max_registrations, DEFAULT_MAX_REGISTRATIONS,
            "case=max_registrations"
        );
        assert_eq!(
            server.max_pending_challenges, DEFAULT_MAX_PENDING_CHALLENGES,
            "case=max_pending"
        );
        assert_eq!(
            server.max_payload_bytes, DEFAULT_MAX_PAYLOAD_BYTES,
            "case=max_payload"
        );
        assert_eq!(server.registration_ttl, RELAY_REGISTRATION_TTL, "case=ttl");
        assert_eq!(
            server.challenge_ttl, RELAY_CHALLENGE_TTL,
            "case=challenge_ttl"
        );
        let client = RelayClientConfig::new("127.0.0.1:7400".parse().unwrap());
        assert_eq!(
            client.max_discovery_targets, DEFAULT_MAX_DISCOVERY_TARGETS,
            "case=max_targets"
        );
        assert_eq!(client.keepalive, RELAY_KEEPALIVE, "case=keepalive");
        assert_eq!(client.connect_retry, RELAY_CONNECT_RETRY, "case=retry");
    }

    #[test]
    fn zero_nonce_fill_is_explicitly_deterministic() {
        let mut fill = ZeroNonceFill;
        let mut out = [9u8; 32];
        fill.fill_nonce(&mut out);
        assert_eq!(out, [0; 32], "case=zero");
    }
}
