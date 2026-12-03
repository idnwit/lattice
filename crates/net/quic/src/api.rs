//! The public handles of a node: `Transport`, `Conn` and the stream halves over the
//! sans-IO `Node` and its owner loop (D56; 12-node.md › Handles, rules 16–21), and the
//! dial rule (`at`, `race`).
//!
//! A handle sends a [`Call`] on the bounded command channel and gets its reply on a
//! oneshot (rule 16). Close and drop never go through the command channel: a connection's
//! close is a `watch` latch, every drop a oneshot (rules 18, 20), so a full channel never
//! loses them. Reads come pushed on each receive half's own channel (rule 17).

use crate::msg::{Cmd, Value};
use crate::owner::{Call, CmdTx, Reply, TransportParts};
use lattice_key::NodeId;
use lattice_link::{LinkParts, RelayStatus};
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::{Transport, TransportError};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::sync::{oneshot, watch};

mod at;
mod conn;
mod race;
mod stream;
#[cfg(test)]
mod tests;

pub use at::{DIAL_BUDGET, Dialed};
pub use conn::QuicConn;
pub use stream::{QuicRecv, QuicSend};

/// What dropping the caller's future does to its call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IfDropped {
    /// The work runs on; its reply is dropped (rule 17).
    Run,
    /// The work stops: the dropped guard closes the channel the owner waits on.
    Stop,
}

/// Sends `cmd` and waits for its reply. A gone owner is `transport.closed`.
pub(crate) async fn call(
    cmd_tx: &CmdTx,
    cmd: Cmd,
    if_dropped: IfDropped,
) -> Result<Reply, TransportError> {
    let (tx, rx) = oneshot::channel();
    let (_guard, cancel) = match if_dropped {
        IfDropped::Run => (None, None),
        IfDropped::Stop => {
            let (guard, cancel) = oneshot::channel::<()>();
            (Some(guard), Some(cancel))
        }
    };
    let call = Call {
        cmd,
        reply: Some(tx),
        cancel,
    };
    cmd_tx
        .send(call)
        .await
        .map_err(|_| TransportError::Closed)?;
    rx.await.map_err(|_| TransportError::Closed)
}

fn into_done(r: Reply) -> Result<(), TransportError> {
    match r {
        Value::Done(r) => r,
        _ => Err(TransportError::Closed),
    }
}

fn into_conn(r: Reply) -> Result<QuicConn, TransportError> {
    match r {
        Value::Conn(r) => r.map(QuicConn::new),
        _ => Err(TransportError::Closed),
    }
}

/// A running node on the link's socket.
///
/// Relay mode dials every peer at its virtual address through a relay registration.
/// Direct mode dials addresses from [`QuicTransport::add_peer`]. The node's relay config,
/// statuses, trust and address are on the `LinkHandle` of the same `lattice_link::bind`.
#[derive(Debug)]
pub struct QuicTransport {
    cmd: CmdTx,
    local_id: NodeId,
    /// The per-node change counter (rule 19).
    network: watch::Sender<u64>,
    /// The home registration's status; `None` in direct-only mode.
    home: Option<watch::Receiver<RelayStatus>>,
    /// Dropped with the transport: its drop signal (rule 20).
    _dropped: oneshot::Sender<()>,
}

impl QuicTransport {
    /// Starts the node on the socket and key of `parts` (15-link.md › Handle). Needs a tokio
    /// runtime: it spawns the owner task.
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] when the TLS config fails or the OS gives no randomness.
    pub fn start(parts: LinkParts) -> Result<Self, TransportError> {
        Ok(Self::new(crate::owner::spawn(parts)?))
    }

    pub(crate) fn new(p: TransportParts) -> Self {
        Self {
            cmd: p.cmd,
            local_id: p.local_id,
            network: p.network,
            home: p.home,
            _dropped: p.dropped,
        }
    }

    /// [`Transport::shutdown`], callable without the trait (binaries that only bind).
    ///
    /// Closes every connection with the generic close, then waits for the peers to be told,
    /// at most `SHUTDOWN_WAIT` (01-transport.md, Transport trait rules 3–4).
    pub async fn shutdown(&self) {
        // A gone owner has nothing left to close.
        call(&self.cmd, Cmd::Shutdown, IfDropped::Run)
            .await
            .map(into_done)
            .ok();
    }

    /// Records where `peer` listens: `connect` dials it there directly.
    pub async fn add_peer(&self, peer: NodeId, addr: SocketAddr) {
        // Only a gone owner fails it; every later dial fails then too.
        call(&self.cmd, Cmd::AddPeer { peer, addr }, IfDropped::Run)
            .await
            .map(into_done)
            .ok();
    }

    /// The home relay's address now; `None` in direct-only mode.
    fn home_addr(&self) -> Option<SocketAddr> {
        let home = self.home.as_ref()?;
        // The `Ref` lives for this expression only (.rules/architecture.md, Ownership 4).
        Some(home.borrow().relay())
    }

    /// A new connection to `peer` through `via`, else the home relay (dial rule).
    async fn dial_relay(
        &self,
        peer: NodeId,
        via: Option<(SocketAddr, NodeId)>,
        limit: Duration,
    ) -> Result<QuicConn, TransportError> {
        into_conn(
            call(
                &self.cmd,
                Cmd::DialRelay { peer, via, limit },
                IfDropped::Stop,
            )
            .await?,
        )
    }

    /// The direct leg of the dial rule: a new QUIC connection to `peer` at `addr`, outside
    /// the reuse table. Cancelling it closes the connection (12-node.md, rule 17).
    pub(crate) async fn dial_direct(
        &self,
        peer: NodeId,
        addr: SocketAddr,
    ) -> Result<QuicConn, TransportError> {
        into_conn(call(&self.cmd, Cmd::DialAt { peer, addr }, IfDropped::Run).await?)
    }

    /// Probes whether `at` is a relay, at most `limit`.
    async fn probe(
        &self,
        at: SocketAddr,
        limit: Duration,
    ) -> Result<Option<ProbeAnswer>, TransportError> {
        match call(&self.cmd, Cmd::Probe { at, limit }, IfDropped::Stop).await? {
            Value::Probe(answer) => Ok(answer),
            _ => Err(TransportError::Closed),
        }
    }
}

impl Transport for QuicTransport {
    type Conn = QuicConn;

    async fn connect(&self, peer: NodeId) -> Result<QuicConn, TransportError> {
        into_conn(call(&self.cmd, Cmd::Connect { peer }, IfDropped::Run).await?)
    }

    async fn accept(&self) -> Result<(NodeId, QuicConn), TransportError> {
        let conn = into_conn(call(&self.cmd, Cmd::Accept, IfDropped::Run).await?)?;
        Ok((conn.peer(), conn))
    }

    fn local_id(&self) -> NodeId {
        self.local_id
    }

    async fn shutdown(&self) {
        QuicTransport::shutdown(self).await;
    }

    /// Bumps the change counter; the loop sees each new value once, so changes coalesce
    /// into one `NetworkChanged` of the node (12-node.md, rule 19; 10-netcore.md, rule 13).
    fn network_changed(&self) {
        self.network.send_modify(|n| *n = n.wrapping_add(1));
    }
}
