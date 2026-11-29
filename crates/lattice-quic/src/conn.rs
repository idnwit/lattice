//! `Transport` over the sans-IO [`crate::node::Node`] and its owner loop
//! ([`crate::owner`]): quinn-proto, one UDP socket, no lock (D56; ROADMAP M2.14).

use crate::config::{Mode, QuicConfig};
use crate::handle::NodeTransport;
use lattice_key::NodeId;
use lattice_transport::{RelayStatus, Transport, TransportError};
use std::net::SocketAddr;

mod at;
mod handles;
mod race;
pub use crate::handle::HomeRelayHandle;
pub use at::{DIAL_BUDGET, Dialed, RelayPin};
pub use handles::{QuicConn, QuicRecv, QuicSend};

/// A bound node: one UDP socket.
///
/// Relay mode dials every peer at its virtual address through a relay registration.
/// Direct mode dials addresses from [`QuicTransport::add_peer`].
#[derive(Debug)]
pub struct QuicTransport {
    node: NodeTransport,
}

impl QuicTransport {
    /// Binds the socket and starts the node.
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] when the socket cannot bind.
    pub async fn bind(cfg: QuicConfig) -> Result<Self, TransportError> {
        let home = match cfg.mode {
            Mode::Direct => None,
            Mode::Relay(relay) => Some(relay),
        };
        let node = crate::owner::spawn(cfg.key, cfg.bind, home).await?;
        Ok(Self { node })
    }

    /// [`Transport::shutdown`], callable without the trait (binaries that only bind).
    ///
    /// Closes every connection with the generic close, then waits for the peers to be told,
    /// at most `SHUTDOWN_WAIT` (01-transport.md, Transport trait rules 3–4).
    pub async fn shutdown(&self) {
        self.node.shutdown().await;
    }

    /// A handle that moves the relay registration to another home relay while this
    /// transport serves. `None` in direct-only mode, which has no relay to move.
    pub fn home_relay_handle(&self) -> Option<HomeRelayHandle> {
        self.node.home_relay_handle()
    }

    /// Records where `peer` listens: `connect` dials it there directly.
    pub async fn add_peer(&self, peer: NodeId, addr: SocketAddr) {
        self.node.add_peer(peer, addr).await;
    }

    /// Records `peer`'s public address: its relay at `relay` with key `relay_id`
    /// (specs/02-connectivity.md, rule 19). `connect` then dials `peer` by registering at
    /// that relay, unless it holds a registration there already; the id comes from this
    /// address, never from first contact (rule 23).
    pub async fn add_peer_relay(&self, peer: NodeId, relay: SocketAddr, relay_id: NodeId) {
        self.node.add_peer_relay(peer, relay, relay_id).await;
    }

    /// Every relay registration's status, the home relay first; empty in direct mode
    /// until a dial registers at a peer's relay. Data for the relay status
    /// (specs/02-connectivity.md, Relay status; ROADMAP M2.10).
    pub fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.node.relay_statuses()
    }

    /// The bound UDP address (resolves a `:0` bind).
    ///
    /// # Errors
    ///
    /// Never today; kept for a socket that can go away.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.node.local_addr())
    }

    /// The network changed or the host woke: changes coalesce into one `NetworkChanged`
    /// of the node (12-node.md, rule 19; 10-netcore.md, rule 13).
    pub fn network_changed(&self) {
        self.node.network_changed();
    }
}

impl Transport for QuicTransport {
    type Conn = QuicConn;

    async fn connect(&self, peer: NodeId) -> Result<QuicConn, TransportError> {
        self.node.connect(peer).await.map(QuicConn::node)
    }

    async fn accept(&self) -> Result<(NodeId, QuicConn), TransportError> {
        let (peer, conn) = self.node.accept().await?;
        Ok((peer, QuicConn::node(conn)))
    }

    fn local_id(&self) -> NodeId {
        self.node.local_id()
    }

    async fn shutdown(&self) {
        QuicTransport::shutdown(self).await;
    }
}
