//! `Transport` over one of two backends.
//!
//! - Direct mode runs on the sans-IO [`crate::node::Node`] and its owner loop
//!   ([`crate::owner`]): quinn-proto, one UDP socket, no lock (D56; ROADMAP M2.14(b)).
//! - Relay mode still runs `quinn` over `MagicSocket` ([`magic::Magic`]) until M2.14(c)
//!   moves `NetCore` into the `Node`.

use crate::config::{Mode, QuicConfig};
use crate::handle::NodeTransport;
use crate::socket::MagicSocket;
use lattice_key::{NodeId, NodeKey};
use lattice_transport::{HomeRelay, RelayStatus, Transport, TransportError};
use std::net::SocketAddr;
use std::sync::Arc;

mod at;
mod dial;
mod handles;
mod magic;
mod race;
pub use at::Dialed;
pub(crate) use handles::conn_err;
pub use handles::{QuicConn, QuicRecv, QuicSend};

/// Moves a relay-mode transport to another home relay (specs/10-settings.md, rule 35).
///
/// Holds no strong reference: the transport stays owned by its host.
#[derive(Debug, Clone)]
pub struct HomeRelayHandle(std::sync::Weak<MagicSocket>);

impl HomeRelayHandle {
    /// Registers at `relay` from now on, on the same UDP socket. Connections through the
    /// old relay stop carrying packets. Returns `false` when the transport is gone.
    pub fn set(&self, relay: HomeRelay) -> bool {
        let Some(socket) = self.0.upgrade() else {
            return false;
        };
        tracing::info!(relay = %relay.addr(), "home relay set");
        socket.set_home_relay(relay);
        true
    }

    /// The home registration's status, updated on each change: the relay id once pinned
    /// (specs/10-settings.md, rule 39), a relay id error, the relay RTT. `None` when the
    /// transport is gone.
    pub fn status(&self) -> Option<tokio::sync::watch::Receiver<RelayStatus>> {
        Some(self.0.upgrade()?.home_status())
    }
}

/// Which code runs the transport.
#[derive(Debug)]
enum Backend {
    /// Relay mode: quinn over the magic socket, until M2.14(c).
    Magic(magic::Magic),
    /// Direct mode: the `Node` owner loop.
    Node(NodeTransport),
}

/// A bound node: one UDP socket.
///
/// Relay mode dials every peer at its virtual address through the magic socket.
/// Direct mode dials addresses from [`QuicTransport::add_peer`].
#[derive(Debug)]
pub struct QuicTransport {
    backend: Backend,
    /// The node key; [`QuicTransport::dial_at`] binds separate transports with it.
    key: Arc<NodeKey>,
}

impl QuicTransport {
    /// Binds the socket and starts the node.
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] when the socket cannot bind.
    pub async fn bind(cfg: QuicConfig) -> Result<Self, TransportError> {
        let key = cfg.key.clone();
        let backend = match cfg.mode {
            Mode::Direct => Backend::Node(crate::owner::spawn(cfg.key, cfg.bind).await?),
            Mode::Relay(relay) => {
                Backend::Magic(magic::Magic::bind(cfg.key, cfg.bind, relay).await?)
            }
        };
        Ok(Self { backend, key })
    }

    /// [`Transport::shutdown`], callable without the trait (binaries that only bind).
    ///
    /// Closes every connection with the generic close, then waits for the peers to be told,
    /// at most `SHUTDOWN_WAIT` (01-transport.md, Transport trait rules 3–4).
    pub async fn shutdown(&self) {
        match &self.backend {
            Backend::Magic(m) => m.shutdown().await,
            Backend::Node(n) => n.shutdown().await,
        }
    }

    /// A handle that moves the relay registration to another home relay while this
    /// transport serves. `None` in direct-only mode, which has no relay to move.
    pub fn home_relay_handle(&self) -> Option<HomeRelayHandle> {
        match &self.backend {
            Backend::Magic(m) => Some(m.home_relay_handle()),
            Backend::Node(_) => None,
        }
    }

    /// Records where `peer` listens. Direct mode dials only known peers; relay mode
    /// ignores it.
    pub async fn add_peer(&self, peer: NodeId, addr: SocketAddr) {
        if let Backend::Node(n) = &self.backend {
            n.add_peer(peer, addr).await;
        }
    }

    /// Records `peer`'s public address: its relay at `relay` with key `relay_id`
    /// (specs/02-connectivity.md, rule 19). Relay mode then dials `peer` by registering at
    /// that relay, unless it holds a registration there already; the id comes from this
    /// address, never from first contact (rule 23). Direct mode ignores it.
    pub fn add_peer_relay(&self, peer: NodeId, relay: SocketAddr, relay_id: NodeId) {
        if let Backend::Magic(m) = &self.backend {
            m.add_peer_relay(peer, relay, relay_id);
        }
    }

    /// Every relay registration's status, the home relay first; empty in direct mode.
    /// Data for the relay status (specs/02-connectivity.md, Relay status; ROADMAP M2.10).
    pub fn relay_statuses(&self) -> Vec<RelayStatus> {
        match &self.backend {
            Backend::Magic(m) => m.relay_statuses(),
            Backend::Node(_) => Vec::new(),
        }
    }

    /// The bound UDP address (resolves a `:0` bind).
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] when the socket is gone.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        match &self.backend {
            Backend::Magic(m) => m.local_addr(),
            Backend::Node(n) => Ok(n.local_addr()),
        }
    }

    /// The network changed or the host woke: changes coalesce into one input of the node
    /// (12-node.md, rule 19). `NetCore` acts on it from M2.14(c); relay mode ignores it.
    pub fn network_changed(&self) {
        if let Backend::Node(n) = &self.backend {
            n.network_changed();
        }
    }
}

impl Transport for QuicTransport {
    type Conn = QuicConn;

    async fn connect(&self, peer: NodeId) -> Result<QuicConn, TransportError> {
        match &self.backend {
            Backend::Magic(m) => m.connect(peer).await,
            Backend::Node(n) => n.connect(peer).await.map(QuicConn::node),
        }
    }

    async fn accept(&self) -> Result<(NodeId, QuicConn), TransportError> {
        match &self.backend {
            Backend::Magic(m) => m.accept().await,
            Backend::Node(n) => {
                let (peer, conn) = n.accept().await?;
                Ok((peer, QuicConn::node(conn)))
            }
        }
    }

    fn local_id(&self) -> NodeId {
        match &self.backend {
            Backend::Magic(m) => m.local_id(),
            Backend::Node(n) => n.local_id(),
        }
    }

    async fn shutdown(&self) {
        QuicTransport::shutdown(self).await;
    }
}
