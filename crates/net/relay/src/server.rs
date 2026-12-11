use crate::types::{
    NonceFill, RejectAllVerifier, RelayPeerId, RelayServerConfig, RelayTransmit, RelayVerifier,
    VerifyDecision, ZeroNonceFill,
};
use crate::wire::{ConnectRejectReason, DiscoveryResult, RelayFrame};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

#[derive(Debug, Clone)]
struct Registration<P> {
    peer: P,
    endpoint: SocketAddr,
    expires_at: Duration,
}

#[derive(Debug, Clone, Copy)]
struct PendingChallenge {
    nonce: [u8; 32],
    expires_at: Duration,
}

/// Sans-IO relay server engine.
///
/// `V` is the cryptographic verification policy and `N` the injected entropy
/// used to mint challenge nonces; the engine itself owns neither cryptography
/// nor randomness. Pending challenges are bounded in count and lifetime and
/// install no peer state (CX-50). The zero-trust default
/// [`RejectAllVerifier`] rejects every connect; compose a real verifier with
/// [`RelayServerEngine::with_verifier`].
#[derive(Debug)]
pub struct RelayServerEngine<P, V = RejectAllVerifier, N = ZeroNonceFill> {
    verifier: V,
    nonce_fill: N,
    config: RelayServerConfig,
    registrations: BTreeMap<u32, Registration<P>>,
    by_peer: BTreeMap<P, u32>,
    by_endpoint: BTreeMap<SocketAddr, u32>,
    pending: BTreeMap<(SocketAddr, P), PendingChallenge>,
    next_conn_id: u32,
}

impl<P> Default for RelayServerEngine<P, RejectAllVerifier, ZeroNonceFill> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P> RelayServerEngine<P, RejectAllVerifier, ZeroNonceFill> {
    /// Creates an empty zero-trust server engine that rejects every connect.
    ///
    /// This constructor exists so composition is secure by default. Its
    /// all-zero challenge nonces are irrelevant because no proof is ever
    /// accepted; use [`RelayServerEngine::with_verifier`] to install real
    /// cryptographic policy and real entropy together.
    #[must_use]
    pub fn new() -> Self {
        Self::with_verifier(
            RelayServerConfig::default(),
            RejectAllVerifier,
            ZeroNonceFill,
        )
    }
}

impl<P, V, N> RelayServerEngine<P, V, N> {
    /// Creates an empty server engine with explicit budgets, verifier, and
    /// challenge entropy.
    #[must_use]
    pub fn with_verifier(config: RelayServerConfig, verifier: V, nonce_fill: N) -> Self {
        Self {
            verifier,
            nonce_fill,
            config,
            registrations: BTreeMap::new(),
            by_peer: BTreeMap::new(),
            by_endpoint: BTreeMap::new(),
            pending: BTreeMap::new(),
            next_conn_id: 1,
        }
    }

    /// Server configuration.
    #[must_use]
    pub const fn config(&self) -> RelayServerConfig {
        self.config
    }

    /// Number of live registrations.
    #[must_use]
    pub fn registration_count(&self) -> usize {
        self.registrations.len()
    }

    /// Number of pending unanswered connect challenges.
    #[must_use]
    pub fn pending_challenge_count(&self) -> usize {
        self.pending.len()
    }

    /// Whether `conn_id` currently names a live registration.
    #[must_use]
    pub fn is_conn_live(&self, conn_id: u32) -> bool {
        self.registrations.contains_key(&conn_id)
    }

    /// Live connection-scoped id for a verified peer, if any.
    #[must_use]
    pub fn conn_id_for_peer(&self, peer: &P) -> Option<u32>
    where
        P: Ord,
    {
        self.by_peer.get(peer).copied()
    }
}

impl<P, V, N> RelayServerEngine<P, V, N>
where
    P: RelayPeerId,
    V: RelayVerifier<P>,
    N: NonceFill,
{
    /// Invalidates every registration belonging to `endpoint`.
    ///
    /// Returns whether a registration was removed. Conn_id invalidation is the
    /// only externally visible effect; no upward peer identity is emitted.
    pub fn disconnect_endpoint(&mut self, endpoint: SocketAddr) -> bool {
        let Some(conn_id) = self.by_endpoint.get(&endpoint).copied() else {
            return false;
        };
        self.remove(conn_id).is_some()
    }

    /// Handles one decoded frame from `source`.
    ///
    /// Forwarding to an unknown or dead conn_id is silently dropped. That is
    /// the deterministic relay behavior for the dead-conn_id case left open
    /// by connectivity TBD; receivers get no automatic failure feedback.
    pub fn handle_at(
        &mut self,
        source: SocketAddr,
        frame: RelayFrame<P>,
        now: Duration,
    ) -> Vec<RelayTransmit> {
        self.expire(now);
        match frame {
            RelayFrame::ConnectHello { peer } => self.hello(source, peer, now),
            RelayFrame::ConnectProof {
                peer,
                nonce,
                signature,
            } => self.proof(source, peer, &nonce, &signature, now),
            RelayFrame::Discover { target } => self.discover(source, target),
            RelayFrame::Forward {
                dest_conn_id,
                payload,
            } => self.forward(source, dest_conn_id, payload),
            RelayFrame::Refresh { conn_id } => self.refresh(source, conn_id, now),
            _ => Vec::new(),
        }
    }

    /// Mints a fresh single-use challenge for `(source, peer)`.
    ///
    /// Pending challenges are bounded: when the table is full and this key is
    /// new, the hello drops silently — the honest client retries, and attacker
    /// hellos can never grow memory beyond budget. A repeated hello for the
    /// same key replaces the pending nonce, so a client that retransmits its
    /// hello always finds its latest challenge valid.
    fn hello(&mut self, source: SocketAddr, peer: P, now: Duration) -> Vec<RelayTransmit> {
        let key = (source, peer);
        if !self.pending.contains_key(&key)
            && self.pending.len() >= self.config.max_pending_challenges
        {
            return Vec::new();
        }
        let mut nonce = [0u8; 32];
        self.nonce_fill.fill_nonce(&mut nonce);
        let challenge = PendingChallenge {
            nonce,
            expires_at: advance(now, self.config.challenge_ttl),
        };
        self.pending.insert(key, challenge);
        vec![self.reply(source, RelayFrame::ConnectChallenge { nonce })]
    }

    /// Consumes a pending challenge and registers the peer when the proof verifies.
    ///
    /// The pending entry is consumed before any check outcome: a nonce is
    /// single-use, so unknown, expired, repeated, mismatched, or badly signed
    /// proofs all reject alike (CX-50) and a retry must start from a fresh
    /// hello. No peer state is installed before verification passes.
    fn proof(
        &mut self,
        source: SocketAddr,
        peer: P,
        nonce: &[u8; 32],
        signature: &[u8; 64],
        now: Duration,
    ) -> Vec<RelayTransmit> {
        let key = (source, peer.clone());
        let pending = self.pending.remove(&key);
        let valid = pending
            .is_some_and(|challenge| now < challenge.expires_at && challenge.nonce == *nonce);
        if !valid || self.verifier.verify_connect(&peer, nonce, signature) == VerifyDecision::Reject
        {
            return vec![self.reply(
                source,
                RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::InvalidProof,
                },
            )];
        }
        self.register(source, peer, now)
    }

    fn register(&mut self, source: SocketAddr, peer: P, now: Duration) -> Vec<RelayTransmit> {
        let replacing = self.by_peer.contains_key(&peer) || self.by_endpoint.contains_key(&source);
        if !replacing && self.registrations.len() >= self.config.max_registrations {
            return vec![self.reply(
                source,
                RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::NoCapacity,
                },
            )];
        }
        if let Some(old) = self.by_peer.get(&peer).copied() {
            self.remove(old);
        }
        if let Some(old) = self.by_endpoint.get(&source).copied() {
            self.remove(old);
        }
        let Some(conn_id) = self.allocate_conn_id() else {
            return vec![self.reply(
                source,
                RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::NoCapacity,
                },
            )];
        };
        let registration = Registration {
            peer: peer.clone(),
            endpoint: source,
            expires_at: advance(now, self.config.registration_ttl),
        };
        self.registrations.insert(conn_id, registration);
        self.by_peer.insert(peer, conn_id);
        self.by_endpoint.insert(source, conn_id);
        vec![self.reply(
            source,
            RelayFrame::ConnectAccept {
                conn_id,
                observed: source,
            },
        )]
    }

    fn discover(&mut self, source: SocketAddr, target: P) -> Vec<RelayTransmit> {
        if !self.by_endpoint.contains_key(&source) {
            return Vec::new();
        }
        let result = self
            .by_peer
            .get(&target)
            .map_or(DiscoveryResult::NotFound, |conn_id| {
                DiscoveryResult::Found { conn_id: *conn_id }
            });
        vec![self.reply(source, RelayFrame::Discovery { target, result })]
    }

    fn forward(
        &mut self,
        source: SocketAddr,
        dest_conn_id: u32,
        payload: bytes::Bytes,
    ) -> Vec<RelayTransmit> {
        let Some(source_conn_id) = self.by_endpoint.get(&source).copied() else {
            return Vec::new();
        };
        if payload.len() > self.config.max_payload_bytes {
            return Vec::new();
        }
        let Some(destination) = self.registrations.get(&dest_conn_id) else {
            return Vec::new();
        };
        vec![self.reply(
            destination.endpoint,
            RelayFrame::Deliver {
                source_conn_id,
                payload,
            },
        )]
    }

    fn refresh(&mut self, source: SocketAddr, conn_id: u32, now: Duration) -> Vec<RelayTransmit> {
        if self.by_endpoint.get(&source) == Some(&conn_id)
            && let Some(registration) = self.registrations.get_mut(&conn_id)
        {
            registration.expires_at = advance(now, self.config.registration_ttl);
        }
        Vec::new()
    }

    /// Expires registrations and pending challenges whose deadlines have passed.
    ///
    /// Returns the number of invalidated conn_ids. Time is caller-supplied;
    /// the engine never reads a clock.
    pub fn expire(&mut self, now: Duration) -> usize {
        self.pending
            .retain(|_, challenge| now < challenge.expires_at);
        let expired: Vec<u32> = self
            .registrations
            .iter()
            .filter_map(|(conn_id, registration)| {
                (now >= registration.expires_at).then_some(*conn_id)
            })
            .collect();
        let count = expired.len();
        for conn_id in expired {
            self.remove(conn_id);
        }
        count
    }

    /// Earliest registration or challenge expiry deadline, if any are live.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Duration> {
        self.registrations
            .values()
            .map(|registration| registration.expires_at)
            .chain(self.pending.values().map(|challenge| challenge.expires_at))
            .min()
    }

    fn allocate_conn_id(&mut self) -> Option<u32> {
        for _ in 0..self.config.max_registrations.saturating_add(1) {
            let candidate = self.next_conn_id;
            self.next_conn_id = if self.next_conn_id == u32::MAX {
                1
            } else {
                self.next_conn_id.saturating_add(1)
            };
            if candidate != 0 && !self.registrations.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    fn remove(&mut self, conn_id: u32) -> Option<Registration<P>> {
        let registration = self.registrations.remove(&conn_id)?;
        self.by_peer.remove(&registration.peer);
        self.by_endpoint.remove(&registration.endpoint);
        Some(registration)
    }

    fn reply(&self, to: SocketAddr, frame: RelayFrame<P>) -> RelayTransmit {
        RelayTransmit::new(to, frame.encode())
    }
}

fn advance(now: Duration, interval: Duration) -> Duration {
    now.checked_add(interval).unwrap_or(Duration::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    fn endpoint(port: u16) -> SocketAddr {
        SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), port)
    }

    /// Deterministic test entropy: a counter stream, distinct nonce per fill.
    fn counter_fill(seed: u8) -> impl FnMut(&mut [u8; 32]) {
        let mut next = u64::from(seed);
        move |out: &mut [u8; 32]| {
            next = next.wrapping_add(1);
            out.fill(0);
            out[..8].copy_from_slice(&next.to_be_bytes());
        }
    }

    fn verify_good(_peer: &[u8; 32], _nonce: &[u8; 32], signature: &[u8; 64]) -> VerifyDecision {
        if signature[0] == 1 {
            VerifyDecision::Accept
        } else {
            VerifyDecision::Reject
        }
    }

    fn accept_all(_peer: &[u8; 32], _nonce: &[u8; 32], _signature: &[u8; 64]) -> VerifyDecision {
        VerifyDecision::Accept
    }

    type TestVerifier = fn(&[u8; 32], &[u8; 32], &[u8; 64]) -> VerifyDecision;
    type TestFill = Box<dyn FnMut(&mut [u8; 32])>;
    type TestServer = RelayServerEngine<[u8; 32], TestVerifier, TestFill>;

    fn accepting_server() -> TestServer {
        RelayServerEngine::with_verifier(
            RelayServerConfig::default(),
            verify_good as TestVerifier,
            Box::new(counter_fill(0)) as TestFill,
        )
    }

    /// Runs one full hello/proof handshake; returns the engine reply frames of
    /// the proof step.
    fn handshake(
        server: &mut TestServer,
        peer: [u8; 32],
        port: u16,
        sig_first: u8,
        now: Duration,
    ) -> Vec<RelayFrame<[u8; 32]>> {
        let out = server.handle_at(endpoint(port), RelayFrame::ConnectHello { peer }, now);
        let Some(action) = out.first() else {
            return Vec::new();
        };
        let Ok(RelayFrame::ConnectChallenge { nonce }) =
            RelayFrame::<[u8; 32]>::decode(action.bytes())
        else {
            return Vec::new();
        };
        let mut signature = [0u8; 64];
        signature[0] = sig_first;
        let out = server.handle_at(
            endpoint(port),
            RelayFrame::ConnectProof {
                peer,
                nonce,
                signature,
            },
            now,
        );
        out.iter()
            .filter_map(|a| RelayFrame::<[u8; 32]>::decode(a.bytes()).ok())
            .collect()
    }

    fn register(server: &mut TestServer, peer: [u8; 32], port: u16) -> u32 {
        handshake(server, peer, port, 1, Duration::ZERO)
            .iter()
            .find_map(|frame| match frame {
                RelayFrame::ConnectAccept { conn_id, .. } => Some(*conn_id),
                _ => None,
            })
            .unwrap_or(0)
    }

    #[test]
    fn hello_mints_distinct_challenges_and_installs_no_peer_state() {
        let mut server = accepting_server();
        let mut nonces = Vec::new();
        for port in 1..=3 {
            let out = server.handle_at(
                endpoint(port),
                RelayFrame::ConnectHello { peer: [1; 32] },
                Duration::ZERO,
            );
            let Some(action) = out.first() else {
                panic!("case=challenge_emitted");
            };
            let Ok(RelayFrame::ConnectChallenge { nonce }) =
                RelayFrame::<[u8; 32]>::decode(action.bytes())
            else {
                panic!("case=challenge_frame");
            };
            nonces.push(nonce);
        }
        assert_ne!(nonces[0], nonces[1], "case=distinct");
        assert_eq!(server.registration_count(), 0, "case=no_registration");
        assert_eq!(server.pending_challenge_count(), 3, "case=pending");
    }

    #[test]
    fn valid_proof_registers_and_zero_trust_default_rejects() {
        let mut server = accepting_server();
        assert_ne!(register(&mut server, [1; 32], 1), 0, "case=registered");
        let mut zero = RelayServerEngine::<[u8; 32]>::new();
        let out = zero.handle_at(
            endpoint(1),
            RelayFrame::ConnectHello { peer: [1; 32] },
            Duration::ZERO,
        );
        assert_eq!(out.len(), 1, "case=zero_trust_still_challenges");
        let mut signature = [0u8; 64];
        signature[0] = 1;
        let out = zero.handle_at(
            endpoint(1),
            RelayFrame::ConnectProof {
                peer: [1; 32],
                nonce: [0; 32],
                signature,
            },
            Duration::ZERO,
        );
        assert!(
            matches!(
                out.first()
                    .and_then(|a| RelayFrame::<[u8; 32]>::decode(a.bytes()).ok()),
                Some(RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::InvalidProof
                })
            ),
            "case=zero_trust_rejects"
        );
    }

    #[test]
    fn bad_signature_unknown_and_repeated_challenges_are_rejected() {
        let mut server = accepting_server();
        // Bad signature.
        let replies = handshake(&mut server, [1; 32], 1, 0, Duration::ZERO);
        assert!(
            matches!(
                replies.first(),
                Some(RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::InvalidProof
                })
            ),
            "case=bad_signature"
        );
        assert_eq!(server.registration_count(), 0, "case=no_peer_state");
        // Repeated: the consumed challenge cannot be reused even with a good signature.
        let out = server.handle_at(
            endpoint(1),
            RelayFrame::ConnectProof {
                peer: [1; 32],
                nonce: [0; 32],
                signature: [1; 64],
            },
            Duration::ZERO,
        );
        assert!(
            matches!(
                out.first()
                    .and_then(|a| RelayFrame::<[u8; 32]>::decode(a.bytes()).ok()),
                Some(RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::InvalidProof
                })
            ),
            "case=unknown_or_repeated"
        );
        assert_eq!(server.registration_count(), 0, "case=still_no_state");
    }

    #[test]
    fn consumed_nonce_cannot_be_replayed_after_success() {
        let mut server = accepting_server();
        let out = server.handle_at(
            endpoint(1),
            RelayFrame::ConnectHello { peer: [1; 32] },
            Duration::ZERO,
        );
        let Ok(RelayFrame::ConnectChallenge { nonce }) =
            RelayFrame::<[u8; 32]>::decode(out[0].bytes())
        else {
            panic!("case=challenge");
        };
        let proof = RelayFrame::ConnectProof {
            peer: [1; 32],
            nonce,
            signature: [1; 64],
        };
        server.handle_at(endpoint(1), proof.clone(), Duration::ZERO);
        assert_eq!(server.registration_count(), 1, "case=first_accept");
        let out = server.handle_at(endpoint(1), proof, Duration::ZERO);
        assert!(
            matches!(
                out.first()
                    .and_then(|a| RelayFrame::<[u8; 32]>::decode(a.bytes()).ok()),
                Some(RelayFrame::ConnectReject { .. })
            ),
            "case=replay_rejected"
        );
    }

    #[test]
    fn expired_challenges_are_rejected_and_evicted() {
        let mut server = accepting_server();
        server.handle_at(
            endpoint(1),
            RelayFrame::ConnectHello { peer: [1; 32] },
            Duration::ZERO,
        );
        assert_eq!(server.pending_challenge_count(), 1, "case=pending");
        let now = crate::RELAY_CHALLENGE_TTL;
        // Any frame handling expires the challenge first; the proof is then unknown.
        let out = server.handle_at(
            endpoint(1),
            RelayFrame::ConnectProof {
                peer: [1; 32],
                nonce: [1; 32],
                signature: [1; 64],
            },
            now,
        );
        assert!(
            matches!(
                out.first()
                    .and_then(|a| RelayFrame::<[u8; 32]>::decode(a.bytes()).ok()),
                Some(RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::InvalidProof
                })
            ),
            "case=expired_reject"
        );
        assert_eq!(server.pending_challenge_count(), 0, "case=evicted");
    }

    #[test]
    fn pending_challenges_are_bounded() {
        let config = RelayServerConfig {
            max_pending_challenges: 1,
            ..RelayServerConfig::default()
        };
        let mut server = RelayServerEngine::with_verifier(
            config,
            accept_all as TestVerifier,
            Box::new(counter_fill(0)) as TestFill,
        );
        for port in 1..=2 {
            server.handle_at(
                endpoint(port),
                RelayFrame::ConnectHello {
                    peer: [port as u8; 32],
                },
                Duration::ZERO,
            );
        }
        assert_eq!(server.pending_challenge_count(), 1, "case=bounded");
    }

    #[test]
    fn conn_ids_are_scoped_live_and_invalidate_on_disconnect() {
        let mut server = accepting_server();
        let a = register(&mut server, [1; 32], 1);
        let b = register(&mut server, [2; 32], 2);
        assert_ne!(a, b, "case=unique_live");
        assert!(server.is_conn_live(a), "case=a_live");
        assert!(server.disconnect_endpoint(endpoint(1)), "case=disconnect");
        assert!(!server.is_conn_live(a), "case=a_invalid");
        assert!(server.is_conn_live(b), "case=b_scoped_independent");
        let out = server.handle_at(
            endpoint(2),
            RelayFrame::Forward {
                dest_conn_id: a,
                payload: Bytes::from_static(b"x"),
            },
            Duration::ZERO,
        );
        assert!(out.is_empty(), "case=dead_conn_dropped");
    }

    #[test]
    fn discovery_reports_found_not_found_and_requires_registration() {
        let mut server = accepting_server();
        let a = register(&mut server, [1; 32], 1);
        let unregistered = server.handle_at(
            endpoint(9),
            RelayFrame::Discover { target: [1; 32] },
            Duration::ZERO,
        );
        assert!(unregistered.is_empty(), "case=unregistered_discovery");
        let out = server.handle_at(
            endpoint(1),
            RelayFrame::Discover { target: [1; 32] },
            Duration::ZERO,
        );
        assert!(
            matches!(
                out.first().and_then(|a| RelayFrame::<[u8; 32]>::decode(a.bytes()).ok()),
                Some(RelayFrame::Discovery {
                    result: DiscoveryResult::Found { conn_id },
                    ..
                }) if conn_id == a
            ),
            "case=found"
        );
        let out = server.handle_at(
            endpoint(1),
            RelayFrame::Discover { target: [2; 32] },
            Duration::ZERO,
        );
        assert!(
            matches!(
                out.first()
                    .and_then(|a| RelayFrame::<[u8; 32]>::decode(a.bytes()).ok()),
                Some(RelayFrame::Discovery {
                    result: DiscoveryResult::NotFound,
                    ..
                })
            ),
            "case=not_found"
        );
    }

    #[test]
    fn forwarding_copies_payload_verbatim_with_source_conn_id() {
        let mut server = accepting_server();
        let a = register(&mut server, [1; 32], 1);
        let b = register(&mut server, [2; 32], 2);
        let payload = Bytes::from_static(b"\0\xffinspect me not");
        let out = server.handle_at(
            endpoint(1),
            RelayFrame::Forward {
                dest_conn_id: b,
                payload: payload.clone(),
            },
            Duration::ZERO,
        );
        let Some(action) = out.first() else {
            return assert_eq!(a, 0, "case=forward_missing");
        };
        assert_eq!(action.to(), endpoint(2), "case=destination");
        assert_eq!(
            RelayFrame::<[u8; 32]>::decode(action.bytes()).unwrap(),
            RelayFrame::Deliver {
                source_conn_id: a,
                payload,
            },
            "case=verbatim"
        );
    }

    #[test]
    fn refresh_keeps_conn_id_stable() {
        let mut server = accepting_server();
        let conn = register(&mut server, [1; 32], 1);
        let out = server.handle_at(
            endpoint(1),
            RelayFrame::Refresh { conn_id: conn },
            Duration::from_secs(30),
        );
        assert!(out.is_empty(), "case=no_ack");
        assert_eq!(server.conn_id_for_peer(&[1; 32]), Some(conn), "case=stable");
        assert_eq!(
            server.expire(Duration::from_secs(80)),
            0,
            "case=refresh_extends"
        );
        assert_eq!(
            server.expire(Duration::from_secs(105)),
            1,
            "case=eventual_expiry"
        );
        assert!(!server.is_conn_live(conn), "case=expired_invalid");
    }

    #[test]
    fn registration_budget_is_enforced_after_verification() {
        let config = RelayServerConfig {
            max_registrations: 1,
            ..RelayServerConfig::default()
        };
        let mut server = RelayServerEngine::with_verifier(
            config,
            accept_all as TestVerifier,
            Box::new(counter_fill(0)) as TestFill,
        );
        let first = register(&mut server, [1; 32], 1);
        assert_ne!(first, 0, "case=first");
        let replies = handshake(&mut server, [2; 32], 2, 1, Duration::ZERO);
        assert!(
            matches!(
                replies.first(),
                Some(RelayFrame::ConnectReject {
                    reason: ConnectRejectReason::NoCapacity
                })
            ),
            "case=capacity"
        );
    }
}
