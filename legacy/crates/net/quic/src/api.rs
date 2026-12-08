//! The public handles of a node: `Transport`, `Conn` and the stream halves over the
//! sans-IO `Node` and its owner loop (D56; 12-node.md › Handles, rules 16–21).
//!
//! A handle sends a [`Call`] on the bounded command channel and gets its reply on a
//! oneshot (rule 16). Close and drop never go through the command channel: a connection's
//! close is a `watch` latch, every drop a oneshot (rules 18, 20), so a full channel never
//! loses them. Reads come pushed on each receive half's own channel (rule 17).

use crate::msg::{Cmd, Value};
use crate::owner::{Call, CmdTx, Reply, TransportParts};
use lattice_key::NodeId;
use lattice_link::LinkParts;
use lattice_transport::{Transport, TransportError};
use tokio::sync::{oneshot, watch};

mod conn;
mod stream;
#[cfg(test)]
mod tests;

pub use conn::QuicConn;
pub use stream::{QuicRecv, QuicSend};

/// Sends `cmd` and waits for its reply. A gone owner is `transport.closed`. Dropping the
/// future drops only the reply (rule 17).
pub(crate) async fn call(cmd_tx: &CmdTx, cmd: Cmd) -> Result<Reply, TransportError> {
    let (tx, rx) = oneshot::channel();
    let call = Call {
        cmd,
        reply: Some(tx),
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
/// QUIC runs only over link peers: `connect` uses the peer's link session, which a host
/// opens first with `LinkHandle::reach` (15-link.md, rule 19). The node's relay config,
/// statuses, trust and reach are on the `LinkHandle` of the same `lattice_link::bind`.
#[derive(Debug)]
pub struct QuicTransport {
    cmd: CmdTx,
    local_id: NodeId,
    /// The per-node change counter (rule 19).
    network: watch::Sender<u64>,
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
            _dropped: p.dropped,
        }
    }

    /// [`Transport::shutdown`], callable without the trait (binaries that only bind).
    ///
    /// Closes every connection with the generic close, then waits for the peers to be told,
    /// at most `SHUTDOWN_WAIT` (01-transport.md, Transport trait rules 3–4).
    pub async fn shutdown(&self) {
        // A gone owner has nothing left to close.
        call(&self.cmd, Cmd::Shutdown).await.map(into_done).ok();
    }
}

impl Transport for QuicTransport {
    type Conn = QuicConn;

    async fn connect(&self, peer: NodeId) -> Result<QuicConn, TransportError> {
        into_conn(call(&self.cmd, Cmd::Connect { peer }).await?)
    }

    async fn accept(&self) -> Result<(NodeId, QuicConn), TransportError> {
        let conn = into_conn(call(&self.cmd, Cmd::Accept).await?)?;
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
