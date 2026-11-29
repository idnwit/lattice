//! Dialing a contact by the dial rule (specs/02-connectivity.md, rule 19a; D54): relay
//! first, else the node itself.
//!
//! Until M2.5 a transport carries one kind of path. A dial the own transport cannot carry
//! goes over a separate transport bound for it (01-transport.md, Connect sequence table).
//! The separate transport lives as long as its connection: quinn drives its endpoint
//! while a connection is open, and the connection holds the magic socket.

use super::{QuicConn, QuicTransport, lock};
use crate::config::{Mode, QuicConfig};
use crate::probe::{Probe, probe_relay};
use crate::socket::same_endpoint;
use lattice_key::NodeId;
use lattice_transport::{HomeRelay, TransportError};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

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
    /// relay `host:port` (specs/02-connectivity.md, rule 21). `None` for a known relay or a
    /// direct dial.
    pub fn learned(&self) -> Option<NodeId> {
        self.learned
    }
}

/// Where a dial goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// Through the home registration: `at` is the own home relay.
    Home,
    /// Through the relay at `at`, whose key is this id.
    Relay(NodeId),
    /// QUIC to `at`: the node itself.
    Direct,
}

impl QuicTransport {
    /// Dials `peer` at `at`, the resolved `host:port` of its contact, on a new connection
    /// (specs/02-connectivity.md, rules 19 and 19a). `pin` is the dialer's relay id pin for
    /// that `host:port`.
    ///
    /// Known relay (the own home relay, or a pin): through it. Otherwise a relay probe
    /// decides: a relay is pinned on first contact ([`Dialed::learned`]); silence means the
    /// node itself. TLS pins `peer` on every path.
    ///
    /// # Errors
    ///
    /// As [`lattice_transport::Transport::connect`]; [`TransportError::RelayNoId`] when the relay sent
    /// no id; [`TransportError::Io`] when a socket cannot bind.
    pub async fn dial_at(
        &self,
        peer: NodeId,
        at: SocketAddr,
        pin: Option<NodeId>,
    ) -> Result<Dialed, TransportError> {
        let (route, learned) = self.route(at, pin).await?;
        tracing::debug!(?peer, %at, ?route, "dial by the dial rule");
        let conn = match route {
            Route::Home => {
                lock(&self.peer_relays).remove(&peer);
                self.connect_new(peer).await?
            }
            Route::Relay(id) if self.socket.is_some() => {
                self.add_peer_relay(peer, at, id);
                self.connect_new(peer).await?
            }
            Route::Direct if self.socket.is_none() => {
                self.add_peer(peer, at);
                self.connect_new(peer).await?
            }
            Route::Relay(id) => {
                let mode = Mode::Relay(HomeRelay::new(at, id));
                self.separate(mode, at).await?.connect_new(peer).await?
            }
            Route::Direct => {
                let other = self.separate(Mode::Direct, at).await?;
                other.add_peer(peer, at);
                other.connect_new(peer).await?
            }
        };
        Ok(Dialed { conn, learned })
    }

    /// Rule 19a: known relay, else the probe's answer.
    async fn route(
        &self,
        at: SocketAddr,
        pin: Option<NodeId>,
    ) -> Result<(Route, Option<NodeId>), TransportError> {
        let home = self.socket.as_ref().map(|s| s.home_addr());
        if home.is_some_and(|h| same_endpoint(h, at)) {
            return Ok((Route::Home, None));
        }
        if let Some(id) = pin {
            return Ok((Route::Relay(id), None));
        }
        let probe = probe_relay(&self.key, at)
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        match probe {
            Probe::Relay(id) => Ok((Route::Relay(id), Some(id))),
            Probe::RelayNoId => Err(TransportError::RelayNoId),
            Probe::Silent => Ok((Route::Direct, None)),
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
