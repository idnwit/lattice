mod internals;
#[cfg(test)]
mod tests;

use crate::types::{RelayClientConfig, RelayPeerId, RelaySigner, RelayTransmit};
use crate::wire::{ConnectRejectReason, DiscoveryResult, RelayFrame};
use bytes::Bytes;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiscoveryState {
    NeedRediscovery,
    /// A discovery request was sent and its reply is outstanding. The request
    /// is retransmitted every `discovery_retry` while the reply is lost,
    /// bounded by `max_discovery_attempts` per burst; a spent burst falls back
    /// to `NeedRediscovery` so the caller's rediscovery cadence owns later
    /// retries instead of wedging in flight forever.
    InFlight {
        next_retry: Duration,
        attempts: usize,
    },
    Resolved {
        conn_id: u32,
    },
}

#[derive(Debug, Clone)]
enum RegistrationState {
    Disconnected,
    /// Hello sent, waiting for the relay's challenge; the hello is
    /// retransmitted on retry because the proof cannot exist yet.
    AwaitingChallenge {
        next_retry: Duration,
    },
    /// Proof sent, waiting for accept; the same proof is retransmitted on
    /// retry because the challenge is still unconsumed and single-use.
    AwaitingAccept {
        nonce: [u8; 32],
        signature: [u8; 64],
        next_retry: Duration,
    },
    Registered {
        conn_id: u32,
        observed: SocketAddr,
        refresh_at: Duration,
    },
}

/// Outputs of the sans-IO relay client engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayClientOutput<P> {
    /// Send these bytes to the caller-owned relay transport.
    Transmit(RelayTransmit),
    /// Registration succeeded and this connection-scoped id is now usable.
    Registered {
        /// Own connection-scoped relay id.
        conn_id: u32,
        /// External endpoint observed by the relay (CX-30).
        observed: SocketAddr,
    },
    /// The relay rejected the connect proof or had no capacity.
    RegistrationRejected {
        /// Rejection class.
        reason: ConnectRejectReason,
    },
    /// The relay connection was explicitly disconnected; all conn_ids are invalid.
    Disconnected,
    /// A discovery request completed on the current relay connection.
    Discovery {
        /// Target peer identity.
        target: P,
        /// Connection-scoped result.
        result: DiscoveryResult,
    },
    /// Opaque payload delivered by the relay.
    Datagram {
        /// Source id scoped to this relay connection.
        source_conn_id: u32,
        /// Peer previously discovered for this id. This is relay-routing evidence,
        /// never authenticated peer identity.
        routing_peer: Option<P>,
        /// Payload bytes copied verbatim by the relay.
        payload: Bytes,
    },
}

/// Sans-IO relay client engine.
///
/// `S` is the single-owner signing boundary injected at construction: the
/// engine owns neither secret keys nor randomness, and callers never supply
/// nonces or signatures — the relay mints the challenge (CX-12) and the
/// signer answers it. Time is an input to [`RelayClientEngine::tick`]; all
/// effects are returned outputs.
#[derive(Debug)]
pub struct RelayClientEngine<P, S> {
    peer: P,
    signer: S,
    config: RelayClientConfig,
    state: RegistrationState,
    discoveries: BTreeMap<P, DiscoveryState>,
    /// Last monotonic time observed through `connect`, `handle_frame` or
    /// `tick`; discovery retry clocks are measured from it because the
    /// request-triggering calls carry no time of their own.
    now: Duration,
}

impl<P: RelayPeerId, S: RelaySigner> RelayClientEngine<P, S> {
    /// Creates a client for `peer` with `signer` using default protocol budgets.
    #[must_use]
    pub fn new(peer: P, relay: SocketAddr, signer: S) -> Self {
        Self::with_config(peer, RelayClientConfig::new(relay), signer)
    }

    /// Creates a client with explicit configuration.
    #[must_use]
    pub fn with_config(peer: P, config: RelayClientConfig, signer: S) -> Self {
        Self {
            peer,
            signer,
            config,
            state: RegistrationState::Disconnected,
            discoveries: BTreeMap::new(),
            now: Duration::ZERO,
        }
    }

    /// Starts or restarts a connect attempt with a fresh connect-hello.
    ///
    /// No nonce or signature is taken: the relay issues the challenge and the
    /// injected signer answers it. The hello is retransmitted while the
    /// challenge is unanswered, the proof while the accept is unanswered.
    pub fn connect(&mut self, now: Duration) -> Vec<RelayClientOutput<P>> {
        self.now = now;
        if matches!(self.state, RegistrationState::Registered { .. }) {
            return Vec::new();
        }
        self.state = RegistrationState::AwaitingChallenge {
            next_retry: advance(now, self.config.connect_retry),
        };
        vec![self.hello_transmit()]
    }

    /// Handles one decoded frame, ignoring frames not from the configured relay.
    pub fn handle_frame(
        &mut self,
        from: SocketAddr,
        frame: RelayFrame<P>,
        now: Duration,
    ) -> Vec<RelayClientOutput<P>> {
        if from != self.config.relay {
            return Vec::new();
        }
        self.now = now;
        match frame {
            RelayFrame::ConnectChallenge { nonce } => self.challenge(nonce, now),
            RelayFrame::ConnectAccept { conn_id, observed } => self.accept(conn_id, observed, now),
            RelayFrame::ConnectReject { reason } => {
                if matches!(
                    self.state,
                    RegistrationState::Disconnected | RegistrationState::Registered { .. }
                ) {
                    return Vec::new();
                }
                self.state = RegistrationState::Disconnected;
                vec![RelayClientOutput::RegistrationRejected { reason }]
            }
            RelayFrame::Discovery { target, result } => self.discovery_reply(target, result),
            RelayFrame::Deliver {
                source_conn_id,
                payload,
            } => self.deliver(source_conn_id, payload),
            _ => Vec::new(),
        }
    }

    /// Emits a hello/proof retry, registration refresh or discovery
    /// retransmission whose deadline has passed.
    pub fn tick(&mut self, now: Duration) -> Vec<RelayClientOutput<P>> {
        self.now = now;
        let mut out = Vec::new();
        match &self.state {
            RegistrationState::AwaitingChallenge { next_retry } if now >= *next_retry => {
                out.push(self.hello_transmit());
                if let RegistrationState::AwaitingChallenge { next_retry } = &mut self.state {
                    *next_retry = advance(now, self.config.connect_retry);
                }
            }
            RegistrationState::AwaitingAccept {
                nonce,
                signature,
                next_retry,
            } if now >= *next_retry => {
                out.push(self.proof_transmit(*nonce, *signature));
                if let RegistrationState::AwaitingAccept { next_retry, .. } = &mut self.state {
                    *next_retry = advance(now, self.config.connect_retry);
                }
            }
            RegistrationState::Registered {
                conn_id,
                refresh_at,
                ..
            } if now >= *refresh_at => {
                let conn_id = *conn_id;
                if let RegistrationState::Registered { refresh_at, .. } = &mut self.state {
                    *refresh_at = advance(now, self.config.keepalive);
                }
                out.push(self.transmit(RelayFrame::Refresh { conn_id }));
            }
            _ => {}
        }
        out.extend(self.drive_discovery_retries(now));
        out
    }

    /// Invalidates this connection's own id and every discovered id.
    ///
    /// Discovery targets are retained in a bounded rediscovery set and are
    /// queried again when a later connect is accepted (CX-16).
    pub fn disconnect(&mut self) -> Vec<RelayClientOutput<P>> {
        self.state = RegistrationState::Disconnected;
        for state in self.discoveries.values_mut() {
            *state = DiscoveryState::NeedRediscovery;
        }
        vec![RelayClientOutput::Disconnected]
    }

    /// Starts or completes discovery of `target` within the current connection scope.
    pub fn discover(&mut self, target: P) -> Vec<RelayClientOutput<P>> {
        if !self.track_target(target.clone()) {
            return Vec::new();
        }
        match self.discoveries.get(&target).copied() {
            Some(DiscoveryState::Resolved { conn_id }) if self.is_registered() => {
                vec![RelayClientOutput::Discovery {
                    target,
                    result: DiscoveryResult::Found { conn_id },
                }]
            }
            Some(DiscoveryState::NeedRediscovery) if self.is_registered() => {
                self.request_discovery(target)
            }
            _ => Vec::new(),
        }
    }

    /// Sends opaque payload bytes directly to a connection-scoped destination id.
    ///
    /// This supports replies to a delivery's source conn_id without requiring the
    /// receiver to perform its own discovery (CX-25). The id is never valid outside
    /// this relay connection.
    pub fn send_to_conn_id(
        &mut self,
        dest_conn_id: u32,
        payload: Bytes,
    ) -> Vec<RelayClientOutput<P>> {
        if dest_conn_id == 0
            || payload.len() > self.config.max_payload_bytes
            || !self.is_registered()
        {
            return Vec::new();
        }
        vec![self.transmit(RelayFrame::Forward {
            dest_conn_id,
            payload,
        })]
    }

    /// Own connection-scoped id while registered.
    #[must_use]
    pub fn own_conn_id(&self) -> Option<u32> {
        match self.state {
            RegistrationState::Registered { conn_id, .. } => Some(conn_id),
            _ => None,
        }
    }

    /// External endpoint observed by the relay while registered.
    #[must_use]
    pub fn observed_endpoint(&self) -> Option<SocketAddr> {
        match self.state {
            RegistrationState::Registered { observed, .. } => Some(observed),
            _ => None,
        }
    }

    /// Whether the registration is currently accepted.
    #[must_use]
    pub fn is_registered(&self) -> bool {
        matches!(self.state, RegistrationState::Registered { .. })
    }

    /// Cached connection-scoped id for `peer`, if discovery resolved it.
    #[must_use]
    pub fn discovered_conn_id(&self, peer: &P) -> Option<u32> {
        if !self.is_registered() {
            return None;
        }
        match self.discoveries.get(peer) {
            Some(DiscoveryState::Resolved { conn_id }) => Some(*conn_id),
            _ => None,
        }
    }

    /// Relay endpoint.
    #[must_use]
    pub const fn relay(&self) -> SocketAddr {
        self.config.relay
    }

    /// Next monotonic deadline for connect retry, refresh or discovery
    /// retransmission. Only deadlines that would still cause a state change
    /// are reported, so a fired deadline never busy-loops.
    #[must_use]
    pub fn deadline(&self) -> Option<Duration> {
        let mut next = match self.state {
            RegistrationState::AwaitingChallenge { next_retry }
            | RegistrationState::AwaitingAccept { next_retry, .. } => Some(next_retry),
            RegistrationState::Registered { refresh_at, .. } => Some(refresh_at),
            RegistrationState::Disconnected => None,
        };
        for state in self.discoveries.values() {
            if let DiscoveryState::InFlight {
                next_retry,
                attempts,
            } = state
            {
                // A burst whose budget is already spent fires one final tick
                // that retires it to rediscovery-pending, then goes quiet.
                if *attempts <= self.config.max_discovery_attempts {
                    next = Some(next.map_or(*next_retry, |cur: Duration| cur.min(*next_retry)));
                }
            }
        }
        next
    }
}

fn advance(now: Duration, interval: Duration) -> Duration {
    now.checked_add(interval).unwrap_or(Duration::MAX)
}
