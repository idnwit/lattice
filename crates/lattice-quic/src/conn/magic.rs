//! Relay mode: upstream `quinn` over `MagicSocket`, until M2.14(c) moves it into the
//! `Node` (D56).

use super::{HomeRelayHandle, QuicConn, conn_err};
use crate::socket::MagicSocket;
use crate::tls::{self, Identity};
use lattice_key::{NodeId, NodeKey};
use lattice_transport::{HomeRelay, RelayStatus, TransportError};
use quinn::rustls::pki_types::CertificateDer;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::dial::{PeerRelay, REGISTER_WAIT};

/// Longest wait of `shutdown` for the peers to be told (01-transport.md, Transport trait
/// rule 3; proposed).
const SHUTDOWN_WAIT: std::time::Duration = crate::node::SHUTDOWN_WAIT;

/// A relay-mode node: one magic socket and one quinn endpoint.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.14(c) (architecture.md, Lock exceptions)"
)]
#[derive(Debug)]
pub(super) struct Magic {
    endpoint: quinn::Endpoint,
    local_id: NodeId,
    pub(super) identity: Identity,
    /// Peers reached through their own relay. Others go through the home relay.
    pub(super) peer_relays: Mutex<BTreeMap<NodeId, PeerRelay>>,
    /// Live connections, reused by `connect` (D4: one per peer pair).
    conns: Mutex<BTreeMap<NodeId, quinn::Connection>>,
    pub(super) socket: Arc<MagicSocket>,
}

impl Magic {
    /// Magic socket at `bind`, registered with `relay` (01-transport.md, Paths).
    ///
    /// Relay path only; direct paths and their cwnd reset land with hole punching (M2.5).
    #[expect(
        clippy::disallowed_types,
        reason = "TBD: removed by M2.14(c) (architecture.md, Lock exceptions)"
    )]
    pub(super) async fn bind(
        key: Arc<NodeKey>,
        bind: SocketAddr,
        relay: HomeRelay,
    ) -> Result<Self, TransportError> {
        let io = |e: std::io::Error| TransportError::Io(e.to_string());
        let udp = tokio::net::UdpSocket::bind(bind).await.map_err(io)?;
        let socket = Arc::new(MagicSocket::new(udp, relay));
        let identity = Identity::new(key.clone());
        let endpoint = quinn::Endpoint::new_with_abstract_socket(
            quinn::EndpointConfig::default(),
            Some(identity.server_config()?),
            socket.clone(),
            Arc::new(quinn::TokioRuntime),
        )
        .map_err(io)?;
        socket.spawn_registrar(key.clone());
        tracing::info!(addr = ?endpoint.local_addr().ok(), relay = %relay.addr(), "quic relay endpoint bound");
        Ok(Self {
            endpoint,
            local_id: key.node_id(),
            identity,
            peer_relays: Mutex::new(BTreeMap::new()),
            conns: Mutex::new(BTreeMap::new()),
            socket,
        })
    }

    pub(super) fn local_id(&self) -> NodeId {
        self.local_id
    }

    /// Closes every connection with the generic close, then waits for the peers to be
    /// told, at most `SHUTDOWN_WAIT` (01-transport.md, Transport trait rules 3–4).
    pub(super) async fn shutdown(&self) {
        // Connections closed before (refused) keep their code: quinn sends each close once.
        self.endpoint.close(crate::node::CLOSE_GENERIC, b"shutdown");
        if tokio::time::timeout(SHUTDOWN_WAIT, self.endpoint.wait_idle())
            .await
            .is_err()
        {
            tracing::debug!("shutdown: peers not told within the wait");
        }
    }

    pub(super) fn home_relay_handle(&self) -> HomeRelayHandle {
        HomeRelayHandle(Arc::downgrade(&self.socket))
    }

    pub(super) fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.socket.relay_statuses()
    }

    pub(super) fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        self.endpoint
            .local_addr()
            .map_err(|e| TransportError::Io(e.to_string()))
    }

    /// A still-open connection to `peer`, if any. Drops closed ones.
    fn live_conn(&self, peer: NodeId) -> Option<quinn::Connection> {
        let mut conns = lock(&self.conns);
        match conns.get(&peer) {
            Some(c) if c.close_reason().is_none() => Some(c.clone()),
            Some(_) => {
                conns.remove(&peer);
                None
            }
            None => None,
        }
    }

    /// Keeps `conn` for reuse and forgets closed ones, so refused peers do not pile up.
    fn remember(&self, peer: NodeId, conn: &quinn::Connection) {
        let mut conns = lock(&self.conns);
        conns.retain(|_, c| c.close_reason().is_none());
        conns.insert(peer, conn.clone());
    }

    pub(super) fn conn(&self, inner: quinn::Connection, peer: NodeId) -> QuicConn {
        QuicConn::quinn(inner, peer, self.socket.clone())
    }

    pub(super) async fn connect(&self, peer: NodeId) -> Result<QuicConn, TransportError> {
        if let Some(inner) = self.live_conn(peer) {
            return Ok(self.conn(inner, peer));
        }
        let (addr, held) = self.dial_addr(peer, REGISTER_WAIT).await?;
        let inner = self
            .handshake(peer, addr)
            .await
            .inspect_err(|_| self.release(held))?;
        self.release_on_close(&inner, held);
        // Two racing connects may both dial; the last one is kept for reuse.
        self.remember(peer, &inner);
        tracing::debug!(?peer, "quic connected");
        Ok(self.conn(inner, peer))
    }

    pub(super) async fn accept(&self) -> Result<(NodeId, QuicConn), TransportError> {
        loop {
            let incoming = self.endpoint.accept().await.ok_or(TransportError::Closed)?;
            let inner = match incoming.await {
                Ok(inner) => inner,
                Err(e) => {
                    // One failed handshake must not stop the accept loop.
                    tracing::debug!(code = conn_err(e).code(), "inbound handshake failed");
                    continue;
                }
            };
            let Some(peer) = peer_node_id(&inner) else {
                // Unreachable with our verifier; refuse rather than guess.
                inner.close(crate::node::CLOSE_GENERIC, b"identity");
                continue;
            };
            // Access control is the host's job (device list), not L1's.
            self.remember(peer, &inner);
            tracing::debug!(?peer, "quic accepted");
            return Ok((peer, self.conn(inner, peer)));
        }
    }

    pub(super) fn endpoint(&self) -> &quinn::Endpoint {
        &self.endpoint
    }
}

/// Locks `m`. Poisoning is ignored: every critical section is one map call.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.14(c) (architecture.md, Lock exceptions)"
)]
pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The verified client key of an accepted connection.
fn peer_node_id(conn: &quinn::Connection) -> Option<NodeId> {
    let certs = conn
        .peer_identity()?
        .downcast::<Vec<CertificateDer<'static>>>()
        .ok()?;
    tls::node_id_from_spki(certs.first()?)
}
