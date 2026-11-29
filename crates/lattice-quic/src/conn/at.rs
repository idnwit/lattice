//! Dialing a contact by the dial rule (specs/02-connectivity.md, rule 19a; D54): the own
//! home relay, else a race of a relay probe and a direct QUIC Initial.
//!
//! Until M2.14(c) a transport carries one kind of path. A leg the own transport cannot
//! carry goes over a separate transport bound for it (01-transport.md, Connect sequence
//! table). The separate transport lives as long as its connection: quinn drives a relay
//! endpoint while a connection is open, and a `Node` drains only when its last handle is
//! gone (12-node.md, rule 20).

use super::race::Won;
use super::{Backend, QuicConn, QuicTransport};
use crate::config::{Mode, QuicConfig};
use crate::probe::DIAL_BUDGET;
use crate::socket::same_endpoint;
use lattice_key::NodeId;
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::{Conn, HomeRelay, PathKind, TransportError};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use tokio::time::Instant;

/// A connection opened by [`QuicTransport::dial_at`].
#[derive(Debug)]
pub struct Dialed {
    conn: QuicConn,
    learned: Option<NodeId>,
}

impl Dialed {
    /// The connection.
    pub fn into_conn(self) -> QuicConn {
        self.conn
    }

    /// The relay id a probe learned for an unpinned relay: the host pins it, keyed by the
    /// relay `host:port` (specs/02-connectivity.md, rules 21 and 21a). `Some` only when the
    /// dial through that relay opened. `None` for a pinned relay, the home relay, or a
    /// direct dial.
    pub fn learned(&self) -> Option<NodeId> {
        self.learned
    }

    /// The path the dial took. [`PathKind::Direct`] means the node answered at `host:port`
    /// itself: a relay id pin for it is wrong, and the host removes it (rule 19a step 7).
    pub fn path(&self) -> PathKind {
        self.conn.path().kind()
    }
}

impl QuicTransport {
    /// Dials `peer` at `at`, the resolved `host:port` of its contact, on a new connection
    /// (specs/02-connectivity.md, rules 19 and 19a). `pin` is the dialer's relay id pin for
    /// that `host:port`.
    ///
    /// The own home relay: through the home registration. Otherwise a relay probe and a
    /// direct QUIC Initial race; the first answer wins and the other leg is cancelled. A
    /// relay is registered at with `pin`, else with the id its `COOKIE` named
    /// ([`Dialed::learned`]). Everything ends within [`DIAL_BUDGET`]. TLS pins `peer` on
    /// every path.
    ///
    /// # Errors
    ///
    /// As [`lattice_transport::Transport::connect`]; [`TransportError::RelayNoId`] when the
    /// relay sent no id and there is no pin; [`TransportError::Unreachable`] when no leg won
    /// within the budget; [`TransportError::Io`] when a socket cannot bind.
    pub async fn dial_at(
        &self,
        peer: NodeId,
        at: SocketAddr,
        pin: Option<NodeId>,
    ) -> Result<Dialed, TransportError> {
        let deadline = Instant::now() + DIAL_BUDGET;
        if let Backend::Magic(m) = &self.backend
            && same_endpoint(m.socket.home_addr(), at)
        {
            tracing::debug!(?peer, %at, "dial through the home relay");
            m.remove_peer_relay(peer);
            let conn = m.connect_new(peer, deadline).await?;
            return Ok(Dialed {
                conn,
                learned: None,
            });
        }
        let won = self.race(peer, at, deadline).await?;
        tracing::debug!(?peer, %at, relay = matches!(won, Won::Relay(_)), "dial race won");
        let (relay_id, learned) = match (won, pin) {
            (Won::Direct(conn), _) => {
                return Ok(Dialed {
                    conn,
                    learned: None,
                });
            }
            (Won::Relay(_), Some(pin)) => (pin, None),
            (Won::Relay(ProbeAnswer::Relay(id)), None) => (id, Some(id)),
            (Won::Relay(ProbeAnswer::RelayNoId), None) => return Err(TransportError::RelayNoId),
        };
        let conn = self.via_relay(peer, at, relay_id, deadline).await?;
        Ok(Dialed { conn, learned })
    }

    /// The relay leg after its win: registers at `at` with `relay_id` and dials `peer`
    /// through it, by `deadline` (rule 19a step 6).
    async fn via_relay(
        &self,
        peer: NodeId,
        at: SocketAddr,
        relay_id: NodeId,
        deadline: Instant,
    ) -> Result<QuicConn, TransportError> {
        if let Backend::Magic(m) = &self.backend {
            m.add_peer_relay(peer, at, relay_id);
            return m.connect_new(peer, deadline).await;
        }
        let mode = Mode::Relay(HomeRelay::new(at, relay_id));
        let other = self.separate(mode, at).await?;
        match &other.backend {
            Backend::Magic(m) => m.connect_new(peer, deadline).await,
            Backend::Node(_) => Err(TransportError::Unreachable),
        }
    }

    /// The direct leg: a new QUIC connection to `peer` at `at`, outside the reuse table,
    /// from this transport's `Node` in direct-only mode, else from a separate direct-only
    /// one (Connect sequence table). Cancelling it closes the connection (12-node.md,
    /// rule 17).
    pub(super) async fn direct_leg(
        &self,
        peer: NodeId,
        at: SocketAddr,
    ) -> Result<QuicConn, TransportError> {
        if let Backend::Node(n) = &self.backend {
            return n.dial_at(peer, at).await.map(QuicConn::node);
        }
        let other = self.separate(Mode::Direct, at).await?;
        match &other.backend {
            Backend::Node(n) => n.dial_at(peer, at).await.map(QuicConn::node),
            Backend::Magic(_) => Err(TransportError::Unreachable),
        }
    }

    /// A transport with the same key in `mode`, on a fresh socket of `at`'s family. It never
    /// registers where the own transport is registered: `at` is no home relay of it.
    async fn separate(&self, mode: Mode, at: SocketAddr) -> Result<QuicTransport, TransportError> {
        let bind: SocketAddr = match at {
            SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        let cfg = QuicConfig {
            key: self.key.clone(),
            mode,
            bind,
        };
        Box::pin(QuicTransport::bind(cfg)).await
    }
}
