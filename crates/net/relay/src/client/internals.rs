//! Private frame handlers and transmit helpers of `RelayClientEngine`.
//!
//! The public surface lives in `super`; this module carries the private
//! machinery behind it so each file stays within the file budget. Methods
//! are `pub(super)`: invisible outside the crate, with no API change.

use super::{DiscoveryState, RegistrationState, RelayClientEngine, RelayClientOutput, advance};
use crate::types::{RelayPeerId, RelaySigner, RelayTransmit};
use crate::wire::{DiscoveryResult, RelayFrame};
use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;

impl<P: RelayPeerId, S: RelaySigner> RelayClientEngine<P, S> {
    /// Retransmits due in-flight discovery requests within their per-burst
    /// budget. A burst whose budget is spent without a reply falls back to
    /// `NeedRediscovery`: the target is not wedged — the caller's next
    /// `discover` or post-connect rediscovery pass starts a fresh burst.
    pub(super) fn drive_discovery_retries(&mut self, now: Duration) -> Vec<RelayClientOutput<P>> {
        let due: Vec<P> = self
            .discoveries
            .iter()
            .filter(|(_, state)| {
                matches!(state, DiscoveryState::InFlight { next_retry, .. } if now >= *next_retry)
            })
            .map(|(target, _)| target.clone())
            .collect();
        let mut out = Vec::new();
        for target in due {
            let Some(DiscoveryState::InFlight { attempts, .. }) = self.discoveries.get(&target)
            else {
                continue;
            };
            if *attempts >= self.config.max_discovery_attempts {
                self.discoveries
                    .insert(target, DiscoveryState::NeedRediscovery);
                continue;
            }
            if let Some(DiscoveryState::InFlight {
                next_retry,
                attempts,
            }) = self.discoveries.get_mut(&target)
            {
                *attempts = attempts.saturating_add(1);
                *next_retry = advance(now, self.config.discovery_retry);
            }
            out.push(self.transmit(RelayFrame::Discover {
                target: target.clone(),
            }));
        }
        out
    }

    /// Answers a relay challenge through the injected signer.
    ///
    /// Challenges arriving while disconnected or registered are ignored. A
    /// fresh challenge while a proof is already in flight is re-signed and
    /// re-sent: the relay mints a new nonce when it re-receives a hello, and
    /// only the newest challenge can succeed.
    pub(super) fn challenge(
        &mut self,
        nonce: [u8; 32],
        now: Duration,
    ) -> Vec<RelayClientOutput<P>> {
        if matches!(
            self.state,
            RegistrationState::Disconnected | RegistrationState::Registered { .. }
        ) {
            return Vec::new();
        }
        let signature = self.signer.sign_nonce(&nonce);
        self.state = RegistrationState::AwaitingAccept {
            nonce,
            signature,
            next_retry: advance(now, self.config.connect_retry),
        };
        vec![self.proof_transmit(nonce, signature)]
    }

    pub(super) fn accept(
        &mut self,
        conn_id: u32,
        observed: SocketAddr,
        now: Duration,
    ) -> Vec<RelayClientOutput<P>> {
        if conn_id == 0 || !matches!(self.state, RegistrationState::AwaitingAccept { .. }) {
            return Vec::new();
        }
        self.state = RegistrationState::Registered {
            conn_id,
            observed,
            refresh_at: advance(now, self.config.keepalive),
        };
        let mut out = vec![RelayClientOutput::Registered { conn_id, observed }];
        let targets: Vec<P> = self.discoveries.keys().cloned().collect();
        for target in targets {
            out.extend(self.request_discovery(target));
        }
        out
    }

    pub(super) fn discovery_reply(
        &mut self,
        target: P,
        result: DiscoveryResult,
    ) -> Vec<RelayClientOutput<P>> {
        if !matches!(
            self.discoveries.get(&target),
            Some(DiscoveryState::InFlight { .. })
        ) || matches!(result, DiscoveryResult::Found { conn_id: 0 })
        {
            return Vec::new();
        }
        match result {
            DiscoveryResult::Found { conn_id } if conn_id != 0 => {
                self.discoveries
                    .insert(target.clone(), DiscoveryState::Resolved { conn_id });
            }
            _ => {
                self.discoveries.remove(&target);
            }
        }
        vec![RelayClientOutput::Discovery { target, result }]
    }

    pub(super) fn deliver(
        &mut self,
        source_conn_id: u32,
        payload: Bytes,
    ) -> Vec<RelayClientOutput<P>> {
        let routing_peer = self
            .discoveries
            .iter()
            .find_map(|(peer, state)| match state {
                DiscoveryState::Resolved { conn_id } if *conn_id == source_conn_id => {
                    Some(peer.clone())
                }
                _ => None,
            });
        vec![RelayClientOutput::Datagram {
            source_conn_id,
            routing_peer,
            payload,
        }]
    }

    pub(super) fn request_discovery(&mut self, target: P) -> Vec<RelayClientOutput<P>> {
        self.discoveries.insert(
            target.clone(),
            DiscoveryState::InFlight {
                next_retry: advance(self.now, self.config.discovery_retry),
                attempts: 0,
            },
        );
        vec![self.transmit(RelayFrame::Discover { target })]
    }

    pub(super) fn track_target(&mut self, target: P) -> bool {
        if self.discoveries.contains_key(&target) {
            return true;
        }
        if self.discoveries.len() >= self.config.max_discovery_targets {
            return false;
        }
        self.discoveries
            .insert(target, DiscoveryState::NeedRediscovery);
        true
    }

    pub(super) fn hello_transmit(&self) -> RelayClientOutput<P> {
        self.transmit(RelayFrame::ConnectHello {
            peer: self.peer.clone(),
        })
    }

    pub(super) fn proof_transmit(
        &self,
        nonce: [u8; 32],
        signature: [u8; 64],
    ) -> RelayClientOutput<P> {
        self.transmit(RelayFrame::ConnectProof {
            peer: self.peer.clone(),
            nonce,
            signature,
        })
    }

    pub(super) fn transmit(&self, frame: RelayFrame<P>) -> RelayClientOutput<P> {
        RelayClientOutput::Transmit(RelayTransmit::new(self.config.relay, frame.encode()))
    }
}
