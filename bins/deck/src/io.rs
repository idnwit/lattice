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
    Config, PairingError, PeerPin, load_or_create_identity, render_config_payload, save_config,
    upsert_and_save_config,
};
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

    /// Atomically upserts and persists `pin` (PAIR-50), then renders the
    /// deck's own payload from the updated config and identity (PAIR-27).
    ///
    /// # Errors
    ///
    /// The stable pairing error class of the identity read or atomic write.
    fn persist_pin(&mut self, pin: PeerPin) -> Result<String, PairingError>;

    /// Atomically restores the configuration persisted before the latest
    /// successful [`Self::persist_pin`] (PAIR-54) and keeps the in-memory
    /// configuration aligned with the restored file.
    ///
    /// # Errors
    ///
    /// `config.io` when the restoring atomic write fails (PAIR-56).
    fn restore_pin(&mut self) -> Result<(), PairingError>;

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
    config: PinStore,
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
            config: PinStore::new(data_dir, config),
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
        self.config.persist(pin)
    }

    fn restore_pin(&mut self) -> Result<(), PairingError> {
        self.config.restore()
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

/// The deck's config snapshot with one-step rollback for PAIR-54.
struct PinStore {
    data_dir: PathBuf,
    current: Config,
    previous: Option<Config>,
}

impl PinStore {
    fn new(data_dir: PathBuf, config: Config) -> Self {
        Self {
            data_dir,
            current: config,
            previous: None,
        }
    }

    fn persist(&mut self, pin: PeerPin) -> Result<String, PairingError> {
        // Read the identity first: a corrupt or unreadable key fails before
        // the config write, so nothing diverges on an identity failure.
        let key = load_or_create_identity(&self.data_dir)?;
        let previous = self.current.clone();
        upsert_and_save_config(&self.data_dir, &mut self.current, pin)?;
        self.previous = Some(previous);
        Ok(render_config_payload(&self.current, &key))
    }

    fn restore(&mut self) -> Result<(), PairingError> {
        let Some(previous) = self.previous.take() else {
            return Ok(());
        };
        save_config(&self.data_dir, &previous)?;
        self.current = previous;
        Ok(())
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
    use lattice_identity::NodeKey;
    use lattice_link_contract::PeerAddr;
    use lattice_pairing::{CONFIG_FILE, Role, load_config};

    use super::*;

    fn pin(seed: u8) -> PeerPin {
        let peer = NodeKey::from_seed([seed; 32]).node_id();
        let chain = Chain::direct("203.0.113.10:9000".parse().expect("endpoint"));
        PeerPin::new(
            peer,
            Some("build box".to_owned()),
            vec![PeerAddr::new(peer, chain)],
        )
        .expect("pin")
    }

    #[test]
    fn pin_store_persist_and_restore_keep_memory_and_disk_aligned() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
        save_config(dir.path(), &config).expect("save config");
        let before = std::fs::read(dir.path().join(CONFIG_FILE)).expect("config");
        let mut store = PinStore::new(dir.path().to_path_buf(), config.clone());
        let payload = store.persist(pin(5)).expect("persist");
        let local = load_or_create_identity(dir.path())
            .expect("identity")
            .node_id();
        assert!(payload.contains(&local.to_hex()), "case=payload");
        assert_eq!(store.current.peers().len(), 1, "case=memory");
        assert_eq!(
            load_config(dir.path()).expect("disk").peers().len(),
            1,
            "case=disk"
        );

        store.restore().expect("restore");
        assert_eq!(store.current, config, "case=restored-memory");
        assert_eq!(
            load_config(dir.path()).expect("disk"),
            config,
            "case=restored-disk"
        );
        assert_eq!(
            std::fs::read(dir.path().join(CONFIG_FILE)).expect("config"),
            before,
            "case=restored-bytes"
        );
    }

    #[test]
    fn pin_store_persist_write_failure_leaves_memory_unchanged() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
        let mut store = PinStore::new(dir.path().to_path_buf(), config.clone());
        // A root-safe deterministic write failure: the target name is a
        // directory, so rename over it fails regardless of process user.
        std::fs::create_dir(dir.path().join(CONFIG_FILE)).expect("config path directory");
        let error = store.persist(pin(6)).expect_err("write fails");
        assert_eq!(error.code(), "config.io", "case=config-io");
        assert_eq!(store.current, config, "case=memory-unchanged");
        assert!(store.previous.is_none(), "case=no-previous");
    }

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
