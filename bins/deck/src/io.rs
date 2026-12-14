//! Narrow real-node I/O boundary used by the deck host.
//!
//! The host owns validation, ordering, and model updates; this boundary only
//! performs the real runtime and persistence effects: atomically writing a
//! pin and rendering the deck payload, installing a live pin in the running
//! node, building one worker uplink, and shutting the node down.

use std::path::PathBuf;

use lattice_link_contract::{Chain, NodeId};
use lattice_node::{LivePinError, NodeConn, NodeDialer, NodeHandle, StatusMap};
use lattice_pairing::{
    Config, PairingError, PeerPin, load_or_create_identity, render_config_payload,
    upsert_and_save_config,
};
use lattice_reliable_contract::ReliableError;
use lattice_reliable_quic::QuicConn;
use lattice_rpc::RpcError;
use tokio::sync::watch;

use crate::uplink::{DialFailure, DialFuture, Uplink};

/// Runtime and persistence effects of the real deck.
///
/// Tests implement this boundary with bounded channels, in-memory
/// connections, and temporary directories, so host tests touch no real
/// network or node.
pub(crate) trait DeckIo<C> {
    /// Local connectivity identity checked by payload validation (PAIR-12).
    fn local_peer_id(&self) -> NodeId;

    /// Atomically upserts and persists `pin` (PAIR-50), then renders the
    /// deck's own payload from the updated config and identity (PAIR-27).
    ///
    /// # Errors
    ///
    /// The stable pairing error class of the identity read or atomic write.
    fn persist_pin(&mut self, pin: PeerPin) -> Result<String, PairingError>;

    /// Installs or replaces `peer` and its chains in the running node
    /// (PAIR-51).
    ///
    /// # Errors
    ///
    /// The node's stable live-pin rejection code.
    fn live_pin(&mut self, peer: NodeId, chains: Vec<Chain>) -> Result<(), LivePinError>;

    /// Builds the connection and status uplink of one worker peer
    /// (RC-19 to RC-21).
    fn uplink(&mut self, peer: NodeId) -> Uplink<C>;

    /// Shuts the running node down when the app quits.
    fn shut_down(&mut self);
}

/// Real implementation over one running `lattice-node` and its data dir.
pub(crate) struct NodeIo {
    data_dir: PathBuf,
    config: Config,
    local_peer_id: NodeId,
    dialer: NodeDialer,
    status: watch::Receiver<StatusMap>,
    node: NodeHandle,
}

impl NodeIo {
    /// Wraps a started node and the startup config snapshot it was built from.
    pub(crate) fn new(data_dir: PathBuf, config: Config, node: NodeHandle) -> Self {
        let local_peer_id = node.local_id();
        let dialer = node.dialer();
        let status = node.status_watch();
        Self {
            data_dir,
            config,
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

    fn persist_pin(&mut self, pin: PeerPin) -> Result<String, PairingError> {
        // Read the identity first: a corrupt or unreadable key fails before
        // the config write, so nothing diverges on an identity failure.
        let key = load_or_create_identity(&self.data_dir)?;
        upsert_and_save_config(&self.data_dir, &mut self.config, pin)?;
        Ok(render_config_payload(&self.config, &key))
    }

    fn live_pin(&mut self, peer: NodeId, chains: Vec<Chain>) -> Result<(), LivePinError> {
        self.node.live_pin(peer, chains)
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
        if let Err(error) = self.node.shutdown() {
            eprintln!("lattice-deck: node shutdown: {error}");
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
