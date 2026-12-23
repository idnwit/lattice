//! The relay engine: registration, forwarding, bounds, and expiry.

mod snapshot;
mod table;
#[cfg(test)]
mod tests;

pub use snapshot::{ClientStatus, WorkerStatus};

use crate::types::{
    NonceMac, RELAY_NONCE_BYTES, RELAY_SIGNATURE_BYTES, RelayPeerId, RelayServerConfig,
    RelayTransmit, RelayVerifier, VerifyDecision, WorkerTag,
};
use crate::wire::RelayFrame;
use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;
use table::Table;

/// Why a valid registration was not installed (RB-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayRefusal {
    /// The total registration bound is reached.
    Total,
    /// The bound of the source IP is reached.
    PerIp,
    /// A live worker already holds the same tag.
    TagTaken,
}

impl RelayRefusal {
    /// Stable machine-readable class.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Total => "relay.refused.total",
            Self::PerIp => "relay.refused.per_ip",
            Self::TagTaken => "relay.refused.tag_taken",
        }
    }
}

/// What one datagram caused: at most one datagram out.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RelayServerOutput {
    transmit: Option<RelayTransmit>,
    refused: Option<RelayRefusal>,
}

impl RelayServerOutput {
    /// The datagram to send, if any.
    #[must_use]
    pub const fn transmit(&self) -> Option<&RelayTransmit> {
        self.transmit.as_ref()
    }

    /// Why a registration was refused, if it was.
    #[must_use]
    pub const fn refused(&self) -> Option<RelayRefusal> {
        self.refused
    }

    fn send<P: RelayPeerId>(to: SocketAddr, frame: &RelayFrame<P>) -> Self {
        Self {
            transmit: Some(RelayTransmit::new(to, frame.encode())),
            refused: None,
        }
    }
}

/// Sans-IO relay server engine.
///
/// `V` verifies registration signatures and `M` is the keyed MAC behind the
/// challenge nonces; the engine owns neither cryptography, randomness, nor a
/// clock, and stores nothing for a nonce it hands out (CX-50).
#[derive(Debug)]
pub struct RelayServerEngine<P, V, M> {
    verifier: V,
    mac: M,
    config: RelayServerConfig,
    table: Table<P>,
}

impl<P, V, M> RelayServerEngine<P, V, M>
where
    P: RelayPeerId,
    V: RelayVerifier<P>,
    M: NonceMac,
{
    /// An empty engine with explicit budgets, verifier, and nonce MAC.
    #[must_use]
    pub fn new(config: RelayServerConfig, verifier: V, mac: M) -> Self {
        Self {
            verifier,
            mac,
            config,
            table: Table::default(),
        }
    }

    /// Handles one decoded datagram from `source`.
    pub fn handle_at(
        &mut self,
        source: SocketAddr,
        frame: RelayFrame<P>,
        now: Duration,
    ) -> RelayServerOutput {
        self.table.expire(now);
        match frame {
            RelayFrame::Register {
                peer,
                nonce,
                signature,
            } => self.register(source, &peer, &nonce, &signature, now),
            RelayFrame::ByWorker { tag, payload } => self.by_worker(source, tag, payload, now),
            RelayFrame::ByClient { client, payload } => self.by_client(source, client, payload),
            // Only the relay sends a challenge (CX-74).
            RelayFrame::Challenge { .. } => RelayServerOutput::default(),
        }
    }

    /// Answers with the current nonce, and installs or renews the
    /// registration only for a valid nonce and signature (CX-5).
    fn register(
        &mut self,
        source: SocketAddr,
        peer: &P,
        nonce: &[u8; RELAY_NONCE_BYTES],
        signature: &[u8; RELAY_SIGNATURE_BYTES],
        now: Duration,
    ) -> RelayServerOutput {
        let epoch = self.epoch(now);
        let current = self.nonce(source, epoch);
        let previous = epoch.checked_sub(1).map(|epoch| self.nonce(source, epoch));
        let mut out = RelayServerOutput::send::<P>(
            source,
            &RelayFrame::Challenge {
                nonce: current,
                observed: source,
            },
        );
        let fresh = current == *nonce || previous == Some(*nonce);
        if fresh && self.verifier.verify_connect(peer, nonce, signature) == VerifyDecision::Accept {
            out.refused = self.table.register(peer, source, now, &self.config).err();
        }
        out
    }

    /// Nonces rotate twice per `challenge_ttl`, so none outlives it.
    fn epoch(&self, now: Duration) -> u128 {
        let length = (self.config.challenge_ttl / 2).as_nanos().max(1);
        now.as_nanos().checked_div(length).unwrap_or_default()
    }

    fn nonce(&mut self, source: SocketAddr, epoch: u128) -> [u8; RELAY_NONCE_BYTES] {
        let mut data = epoch.to_be_bytes().to_vec();
        match source.ip() {
            std::net::IpAddr::V4(ip) => data.extend_from_slice(&ip.octets()),
            std::net::IpAddr::V6(ip) => data.extend_from_slice(&ip.octets()),
        }
        data.extend_from_slice(&source.port().to_be_bytes());
        self.mac.mac(&data)
    }

    fn by_worker(
        &mut self,
        source: SocketAddr,
        tag: WorkerTag,
        payload: Bytes,
        now: Duration,
    ) -> RelayServerOutput {
        if payload.len() > self.config.max_payload_bytes {
            return RelayServerOutput::default();
        }
        match self.table.client_datagram(source, tag, now, &self.config) {
            Some(worker) => RelayServerOutput::send::<P>(
                worker,
                &RelayFrame::ByClient {
                    client: source,
                    payload,
                },
            ),
            None => RelayServerOutput::default(),
        }
    }

    fn by_client(
        &mut self,
        source: SocketAddr,
        client: SocketAddr,
        payload: Bytes,
    ) -> RelayServerOutput {
        if payload.len() > self.config.max_payload_bytes {
            return RelayServerOutput::default();
        }
        match self.table.worker_datagram(source, client) {
            Some(tag) => {
                RelayServerOutput::send::<P>(client, &RelayFrame::ByWorker { tag, payload })
            }
            None => RelayServerOutput::default(),
        }
    }

    /// Drops registrations and clients that are due at `now`.
    pub fn expire(&mut self, now: Duration) {
        self.table.expire(now);
    }

    /// Earliest registration or client expiry, if anything is live.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Duration> {
        self.table.next_deadline()
    }

    /// Number of live registrations.
    #[must_use]
    pub fn registration_count(&self) -> usize {
        self.table.len()
    }

    /// Read-only view of every registered worker and its remembered clients.
    #[must_use]
    pub fn snapshot(&self) -> Vec<WorkerStatus<P>> {
        self.table.snapshot()
    }
}
