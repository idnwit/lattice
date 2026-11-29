//! Relay-mode dialing: the home relay or a peer's own relay (01-transport.md, Connect
//! sequence steps 3 and 7).

use super::magic::{Magic, lock};
use super::{QuicConn, conn_err};
use crate::tls;
use lattice_key::NodeId;
use lattice_transport::TransportError;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::time::Instant;

/// Relay mode: how long `connect` waits for the relay registration before it fails
/// with `transport.unreachable` or `relay.id_mismatch` (01-transport.md, Connect sequence
/// step 3).
pub(super) const REGISTER_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// A peer's relay address (`Contact::Relay`, resolved): where the dialer registers to
/// reach it (01-transport.md, Connect sequence step 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PeerRelay {
    addr: SocketAddr,
    relay_id: NodeId,
}

impl Magic {
    /// Records `peer`'s relay at `relay` with key `relay_id` (specs/02-connectivity.md,
    /// rule 19).
    pub(super) fn add_peer_relay(&self, peer: NodeId, relay: SocketAddr, relay_id: NodeId) {
        let via = PeerRelay {
            addr: relay,
            relay_id,
        };
        lock(&self.peer_relays).insert(peer, via);
    }

    /// Forgets `peer`'s own relay: it is dialed through the home relay.
    pub(super) fn remove_peer_relay(&self, peer: NodeId) {
        lock(&self.peer_relays).remove(&peer);
    }

    /// Where quinn dials `peer`, and the peer relay registration the dial holds. Waits for
    /// the registration first, at most `limit` (Connect sequence step 3).
    pub(super) async fn dial_addr(
        &self,
        peer: NodeId,
        limit: std::time::Duration,
    ) -> Result<(SocketAddr, Option<SocketAddr>), TransportError> {
        let socket = &self.socket;
        let via = lock(&self.peer_relays).get(&peer).copied();
        let held = match via {
            Some(v) => socket
                .dial_via(peer, v.addr, v.relay_id, limit)
                .await
                .map(|()| Some(v.addr)),
            None => socket.wait_home(limit).await.map(|()| None),
        };
        let held = held.inspect_err(|e| {
            tracing::debug!(
                ?peer,
                code = e.code(),
                "relay not registered: connect fails"
            );
        })?;
        let Some(addr) = socket.virtual_addr(peer) else {
            self.release(held);
            return Err(TransportError::Unreachable);
        };
        Ok((addr, held))
    }

    /// Gives back the use of a peer's relay taken by a dial.
    pub(super) fn release(&self, held: Option<SocketAddr>) {
        if let Some(addr) = held {
            self.socket.release(addr);
        }
    }

    /// Releases the peer relay `held` once `conn` closes: the registration there ends
    /// with its last connection (Connect sequence step 7).
    pub(super) fn release_on_close(&self, conn: &quinn::Connection, held: Option<SocketAddr>) {
        let Some(addr) = held else {
            return;
        };
        let (conn, socket) = (conn.clone(), Arc::downgrade(&self.socket));
        tokio::spawn(async move {
            conn.closed().await;
            if let Some(socket) = socket.upgrade() {
                socket.release(addr);
            }
        });
    }

    /// Dials `peer` at `addr` and checks it presents the dialed key.
    #[expect(
        clippy::disallowed_types,
        reason = "TBD: removed by M2.15 step 1 (architecture.md, Lock exceptions)"
    )]
    pub(super) async fn handshake(
        &self,
        peer: NodeId,
        addr: SocketAddr,
    ) -> Result<quinn::Connection, TransportError> {
        let mismatch = Arc::new(AtomicBool::new(false));
        let cfg = self.identity.client_config(peer, Some(mismatch.clone()))?;
        let connecting = self
            .endpoint()
            .connect_with(cfg, addr, tls::SERVER_NAME)
            .map_err(|e| TransportError::Io(e.to_string()))?;
        match connecting.await {
            Ok(inner) => Ok(inner),
            Err(_) if mismatch.load(Ordering::SeqCst) => {
                tracing::warn!(?peer, "dialed peer presented another key");
                Err(TransportError::IdentityMismatch)
            }
            Err(e) => Err(conn_err(e)),
        }
    }

    /// Dials `peer` on a new connection, even when one is open, and keeps it out of the
    /// reuse map. For an exchange that must reach the peer's accept loop, such as a pairing
    /// dial while the peer's link connection is open (specs/01-pairing.md, rule 7). The
    /// registration and the handshake end by `deadline` (specs/02-connectivity.md, rule 19a
    /// step 8).
    ///
    /// # Errors
    ///
    /// As [`lattice_transport::Transport::connect`]; [`TransportError::Unreachable`] when
    /// `deadline` passes during the handshake.
    pub(super) async fn connect_new(
        &self,
        peer: NodeId,
        deadline: Instant,
    ) -> Result<QuicConn, TransportError> {
        let left = deadline.saturating_duration_since(Instant::now());
        let (addr, held) = self.dial_addr(peer, left).await?;
        let shake = tokio::time::timeout_at(deadline, self.handshake(peer, addr)).await;
        let inner = shake
            .unwrap_or(Err(TransportError::Unreachable))
            .inspect_err(|_| self.release(held))?;
        self.release_on_close(&inner, held);
        Ok(self.conn(inner, peer))
    }
}
