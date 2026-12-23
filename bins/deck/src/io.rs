//! Narrow real-node I/O boundary used by the deck host.
//!
//! The host owns validation, ordering, and model updates; this boundary only
//! performs the real runtime effects: installing or cancelling a pending pin
//! in the running node, building one worker uplink, and shutting the node
//! down. A pin reaches `config.toml` only once its peer
//! connected.

use lattice_link_contract::NodeId;
use lattice_node::{NodeConn, NodeDialer, NodeHandle, PairingHandle, PinStates, StatusMap};
use lattice_pairing::PeerPin;
use lattice_reliable_contract::ReliableError;
use lattice_reliable_quic::QuicConn;
use lattice_rpc::RpcError;
use tokio::sync::watch;

use crate::error::DeckError;
use crate::uplink::{DialFailure, DialFuture, Uplink};

/// Runtime and persistence effects of the real deck.
///
/// Tests implement this boundary with bounded channels, in-memory
/// connections, and temporary directories, so host tests touch no real
/// network or node.
pub(crate) trait DeckIo<C> {
    /// Local connectivity identity checked by payload validation (PAIR-12).
    fn local_peer_id(&self) -> NodeId;

    /// Installs `pin` into the running node as pending, without writing it.
    /// Returns a stable code on failure.
    fn add_pin(&mut self, pin: PeerPin) -> Result<(), &'static str>;

    /// Ends the pending attempt of `peer` and restores its older pin (AW-12).
    fn cancel_pin(&mut self, peer: NodeId);

    /// Every change of a pin's pending state, when this boundary has one.
    fn pin_states(&mut self) -> Option<watch::Receiver<PinStates>> {
        None
    }

    /// Builds the connection and status uplink of one worker peer
    /// (RC-19 to RC-21).
    fn uplink(&mut self, peer: NodeId) -> Uplink<C>;

    /// Shuts the running node down when the app quits.
    fn shut_down(&mut self);
}

/// Real implementation over one running `lattice-node`.
pub(crate) struct NodeIo {
    pairing: PairingHandle,
    local_peer_id: NodeId,
    dialer: NodeDialer,
    status: watch::Receiver<StatusMap>,
    node: NodeHandle,
}

impl NodeIo {
    /// Wraps a started node and its pairing service.
    pub(crate) fn new(node: NodeHandle, pairing: PairingHandle) -> Self {
        let local_peer_id = node.local_id();
        let dialer = node.dialer();
        let status = node.status_watch();
        Self {
            pairing,
            local_peer_id,
            dialer,
            status,
            node,
        }
    }

    /// A clone of the node's status watch of every pinned peer (CX-48).
    #[cfg(test)]
    pub(crate) fn status_watch(&self) -> watch::Receiver<StatusMap> {
        self.status.clone()
    }
}

impl DeckIo<QuicConn> for NodeIo {
    fn local_peer_id(&self) -> NodeId {
        self.local_peer_id
    }

    fn add_pin(&mut self, pin: PeerPin) -> Result<(), &'static str> {
        self.pairing.add(pin).map_err(|error| error.code())
    }

    fn cancel_pin(&mut self, peer: NodeId) {
        self.pairing.cancel(peer);
    }

    fn pin_states(&mut self) -> Option<watch::Receiver<PinStates>> {
        Some(self.pairing.states())
    }

    fn uplink(&mut self, peer: NodeId) -> Uplink<QuicConn> {
        let dialer = self.dialer.clone();
        Uplink {
            peer,
            dial: Box::new(move || dial(dialer.clone(), peer)),
            status: self.status.clone(),
        }
    }

    fn shut_down(&mut self) {
        match self.node.shutdown() {
            Ok(()) => tracing::info!("deck node shut down"),
            Err(error) => {
                let error = DeckError::node(error);
                tracing::error!(
                    code = error.code(),
                    detail = error.message(),
                    "deck node shutdown failed"
                );
                // Keep an operator notice on stderr when the log sink itself is wedged.
                eprintln!("{}: {}", error.code(), error.message());
            }
        }
    }
}

fn dial(dialer: NodeDialer, peer: NodeId) -> DialFuture<QuicConn> {
    Box::pin(async move {
        dialer
            .connect(peer)
            .await
            .map(NodeConn::into_rpc)
            .map_err(|error| dial_failure(&error))
    })
}

/// RL-15 re-dials only an `Unreachable` dial; anything else is final.
fn dial_failure(error: &RpcError) -> DialFailure {
    match error {
        RpcError::Reliable(ReliableError::Unreachable) => DialFailure::Redialed(error.code()),
        _ => DialFailure::Final(error.code()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unreachable_dial_is_redialed() {
        let unreachable = RpcError::Reliable(ReliableError::Unreachable);
        assert_eq!(
            dial_failure(&unreachable),
            DialFailure::Redialed("reliable.unreachable"),
            "case=unreachable"
        );
        let auth = RpcError::Reliable(ReliableError::Auth);
        assert!(
            matches!(dial_failure(&auth), DialFailure::Final(_)),
            "case=auth"
        );
    }
}
