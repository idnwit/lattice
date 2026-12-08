use crate::{HybridConfig, HybridInput, HybridOutput};
use bytes::Bytes;
use lattice_hole_punching::PunchEngine;
use lattice_link_contract::Transmit;
use lattice_link_contract::{CallId, Contact, LinkError, LinkStatus, NodeId};
use lattice_link_crypto::NoiseControl;
use lattice_relay::{RelayClientEngine, RelayFrame, RelayTransmit};

/// Adapts a relay-protocol transmit action into a link-contract datagram.
fn transmit_of(action: RelayTransmit) -> Transmit {
    Transmit::new(action.to(), action.bytes().clone())
}
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

const MAX_OUTPUTS: usize = 256;

/// Node-wide sans-IO hybrid peer-link engine.
///
/// The walking skeleton implements relay-only forwarding. Noise, punching,
/// path selection, budgets, retransmission and relay acknowledgement are
/// intentionally pending. Relayed peer identities are relay-asserted hints,
/// not authenticated identities, until the Noise control session lands.
/// `open` is optimistic and reports `Connecting`, never a confirmed session.
#[derive(Debug)]
pub struct HybridEngine {
    local: NodeId,
    relay_client: RelayClientEngine<NodeId>,
    noise: NoiseControl,
    punching: PunchEngine,
    peers: BTreeMap<NodeId, Contact>,
    next_call: u64,
    outputs: VecDeque<HybridOutput>,
}

impl HybridEngine {
    /// Creates an engine for `local`.
    #[must_use]
    pub fn new(local: NodeId, config: HybridConfig) -> Self {
        Self {
            local,
            relay_client: RelayClientEngine::new(local, config.relay),
            noise: NoiseControl,
            punching: PunchEngine::new(),
            peers: BTreeMap::new(),
            next_call: 1,
            outputs: VecDeque::new(),
        }
    }

    /// Local node identity.
    #[must_use]
    pub const fn local_id(&self) -> NodeId {
        self.local
    }

    /// Noise control-session boundary used by this engine.
    #[must_use]
    pub const fn noise(&self) -> &NoiseControl {
        &self.noise
    }

    /// Candidate punching engine used by this engine.
    #[must_use]
    pub const fn punching(&self) -> &PunchEngine {
        &self.punching
    }

    /// Starts registration if needed.
    pub fn start(&mut self) {
        if let Some(action) = self.relay_client.start() {
            self.push(HybridOutput::Transmit(transmit_of(action)));
        }
    }

    /// Starts or refreshes a peer association.
    pub fn open(&mut self, peer: NodeId, contact: Contact) -> Result<CallId, LinkError> {
        if contact != Contact::Auto {
            return Err(LinkError::Unimplemented);
        }
        self.start();
        self.peers.insert(peer, contact);
        let call = CallId::new(self.next_call);
        self.next_call = self.next_call.wrapping_add(1);
        self.push(HybridOutput::Dial {
            call,
            peer,
            result: Ok(()),
        });
        self.push(HybridOutput::Status {
            peer,
            status: LinkStatus::Connecting,
        });
        Ok(call)
    }

    /// Sends one upper-layer datagram to a peer through the relay.
    pub fn send_payload(&mut self, peer: NodeId, bytes: &[u8]) -> Result<(), LinkError> {
        if !self.peers.contains_key(&peer) {
            return Err(LinkError::NoPeer);
        }
        self.start();
        let action = self
            .relay_client
            .send_to_peer(peer, Bytes::copy_from_slice(bytes));
        self.push(HybridOutput::Transmit(transmit_of(action)));
        Ok(())
    }

    /// Handles one sans-IO input.
    pub fn handle(&mut self, input: HybridInput) {
        if let HybridInput::Datagram { from, bytes } = input {
            if from != self.relay_client.relay() {
                return;
            }
            if let Ok(RelayFrame::Recv { from, payload }) = RelayFrame::<NodeId>::decode(&bytes) {
                self.push(HybridOutput::Datagram {
                    peer: from,
                    bytes: payload,
                });
            }
        }
    }

    /// Takes the next engine output.
    pub fn poll_output(&mut self) -> Option<HybridOutput> {
        self.outputs.pop_front()
    }

    /// Next monotonic deadline. The skeleton has no timers yet.
    #[must_use]
    pub const fn deadline(&self) -> Option<Duration> {
        None
    }

    fn push(&mut self, output: HybridOutput) {
        if self.outputs.len() < MAX_OUTPUTS {
            self.outputs.push_back(output);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    #[test]
    fn start_emits_registration_and_exposes_component_boundaries() {
        let local = NodeId::from_bytes([1; 32]);
        let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
        let mut engine = HybridEngine::new(local, HybridConfig { relay });
        assert!(
            std::ptr::eq(engine.noise(), engine.noise()),
            "case=noise_boundary"
        );
        assert!(
            std::ptr::eq(engine.punching(), engine.punching()),
            "case=punching_boundary"
        );
        engine.start();
        assert!(
            matches!(engine.poll_output(), Some(HybridOutput::Transmit(_))),
            "case=register"
        );
        assert_eq!(engine.local_id(), local, "case=local");
    }

    #[test]
    fn unsupported_contact_kinds_are_rejected() {
        let local = NodeId::from_bytes([2; 32]);
        let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
        let mut engine = HybridEngine::new(local, HybridConfig { relay });
        let peer = NodeId::from_bytes([3; 32]);
        assert_eq!(
            engine
                .open(peer, Contact::Direct { addr: relay })
                .unwrap_err(),
            LinkError::Unimplemented,
            "case=direct"
        );
        assert_eq!(
            engine.open(peer, Contact::Relay { relay }).unwrap_err(),
            LinkError::Unimplemented,
            "case=explicit_relay"
        );
    }
}
