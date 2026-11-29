//! Dialing: the home relay, a peer's own relay (01-transport.md, Connect sequence steps 3
//! and 7), or a direct address.

use super::{QuicTransport, conn_err, lock};
use crate::tls;
use lattice_key::NodeId;
use lattice_transport::TransportError;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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

impl QuicTransport {
    /// Records `peer`'s public address: its relay at `relay` with key `relay_id`
    /// (specs/02-connectivity.md, rule 19). Relay mode then dials `peer` by registering at
    /// that relay, unless it holds a registration there already; the id comes from this
    /// address, never from first contact (rule 23). Direct mode ignores it.
    pub fn add_peer_relay(&self, peer: NodeId, relay: SocketAddr, relay_id: NodeId) {
        let via = PeerRelay {
            addr: relay,
            relay_id,
        };
        lock(&self.peer_relays).insert(peer, via);
    }

    /// Where quinn dials `peer`, and the peer relay registration the dial holds. Relay
    /// mode waits for the registration first, at most `limit` (Connect sequence step 3).
    pub(super) async fn dial_addr(
        &self,
        peer: NodeId,
        limit: std::time::Duration,
    ) -> Result<(SocketAddr, Option<SocketAddr>), TransportError> {
        let Some(socket) = &self.socket else {
            let addr = lock(&self.peers).get(&peer).copied();
            return addr.map(|a| (a, None)).ok_or(TransportError::Unreachable);
        };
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
        if let (Some(socket), Some(addr)) = (&self.socket, held) {
            socket.release(addr);
        }
    }

    /// Releases the peer relay `held` once `conn` closes: the registration there ends
    /// with its last connection (Connect sequence step 7).
    pub(super) fn release_on_close(&self, conn: &quinn::Connection, held: Option<SocketAddr>) {
        let (Some(socket), Some(addr)) = (&self.socket, held) else {
            return;
        };
        let (conn, socket) = (conn.clone(), Arc::downgrade(socket));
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
        let cfg = self.identity.client_config(peer, mismatch.clone())?;
        let connecting = self
            .endpoint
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
}
