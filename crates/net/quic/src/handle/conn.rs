//! The connection handle (12-node.md, rules 12, 18 and 20).

use super::{Call, CmdTx, NodeRecv, NodeSend, Reply, call, into_stream};
use crate::node::{Cmd, ConnKey, Shown};
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_transport::{CloseReason, LinkStatus, PathInfo, TransportError};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

/// What every clone of one connection handle shares.
#[derive(Debug)]
pub(crate) struct ConnShared {
    key: ConnKey,
    peer: NodeId,
    cmd: CmdTx,
    /// The connection's close latch: the first close wins (rule 18).
    close: Arc<watch::Sender<Option<CloseReason>>>,
    datagram_max: usize,
    /// Sent on the last drop with the latch value then (rule 18).
    dropped: Option<oneshot::Sender<Option<CloseReason>>>,
}

impl Drop for ConnShared {
    fn drop(&mut self) {
        if let Some(tx) = self.dropped.take() {
            let close = *self.close.borrow();
            // A gone owner closed the connection already.
            tx.send(close).ok();
        }
    }
}

/// One connection handle. Clones share the close latch and the drop signal; each has its
/// own status receiver (rule 12).
#[derive(Debug)]
pub(crate) struct NodeConn {
    shared: Arc<ConnShared>,
    status: watch::Receiver<Shown>,
}

impl Clone for NodeConn {
    /// The clone's first `status_changed` returns the current value at once (01-transport.md,
    /// Transport trait rule 5).
    fn clone(&self) -> Self {
        let mut status = self.status.clone();
        status.mark_changed();
        Self {
            shared: self.shared.clone(),
            status,
        }
    }
}

/// Everything the owner loop gives a new connection handle.
pub(crate) struct ConnParts {
    pub(crate) key: ConnKey,
    pub(crate) peer: NodeId,
    pub(crate) cmd: CmdTx,
    pub(crate) close: Arc<watch::Sender<Option<CloseReason>>>,
    pub(crate) status: watch::Receiver<Shown>,
    pub(crate) datagram_max: usize,
    pub(crate) dropped: oneshot::Sender<Option<CloseReason>>,
}

impl NodeConn {
    pub(crate) fn new(p: ConnParts) -> Self {
        let mut status = p.status;
        status.mark_changed();
        let shared = Arc::new(ConnShared {
            key: p.key,
            peer: p.peer,
            cmd: p.cmd,
            close: p.close,
            datagram_max: p.datagram_max,
            dropped: Some(p.dropped),
        });
        Self { shared, status }
    }

    /// Takes back a handle no caller got (rule 17): no drop signal follows.
    pub(crate) fn disarm(self) {
        if let Ok(mut shared) = Arc::try_unwrap(self.shared) {
            shared.dropped = None;
        }
    }

    pub(crate) async fn open_bi(&self) -> Result<(NodeSend, NodeRecv), TransportError> {
        let conn = self.shared.key;
        into_stream(call(&self.shared.cmd, Cmd::OpenBi { conn }).await?)
    }

    pub(crate) async fn accept_bi(&self) -> Result<(NodeSend, NodeRecv), TransportError> {
        let conn = self.shared.key;
        into_stream(call(&self.shared.cmd, Cmd::AcceptBi { conn }).await?)
    }

    /// A full command channel is loss, like a lost UDP datagram (rule 19).
    pub(crate) fn send_datagram(&self, bytes: Bytes) -> Result<(), TransportError> {
        if bytes.len() > self.shared.datagram_max {
            return Err(TransportError::DatagramTooLarge);
        }
        let call = Call {
            cmd: Cmd::SendDatagram {
                conn: self.shared.key,
                bytes,
            },
            reply: None,
            cancel: None,
        };
        match self.shared.cmd.try_send(call) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => Ok(()),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(TransportError::Closed),
        }
    }

    /// Not cancel-safe: no caller cancels it (rule 17).
    pub(crate) async fn recv_datagram(&self) -> Result<Bytes, TransportError> {
        let conn = self.shared.key;
        match call(&self.shared.cmd, Cmd::RecvDatagram { conn }).await? {
            Reply::Datagram(r) => r,
            _ => Err(TransportError::Closed),
        }
    }

    pub(crate) fn path(&self) -> PathInfo {
        self.status.borrow().link.path()
    }

    /// The next status; the end once the connection ended (rule 12). Cancel-safe: the
    /// receiver keeps what it saw, so a value sent while no call waits is not lost.
    pub(crate) async fn status_changed(&mut self) -> Result<LinkStatus, TransportError> {
        let ended = self.status.borrow().ended.clone();
        if let Some(e) = ended {
            return Err(e);
        }
        // A gone sender: the owner forgot the connection or exited.
        self.status
            .changed()
            .await
            .map_err(|_| TransportError::Closed)?;
        let shown = self.status.borrow_and_update().clone();
        match shown.ended {
            Some(e) => Err(e),
            None => Ok(shown.link),
        }
    }

    pub(crate) fn remote_id(&self) -> NodeId {
        self.shared.peer
    }

    /// Sets the close latch, only while unset: never blocks (rule 18).
    pub(crate) fn close(&self, reason: CloseReason) {
        self.shared.close.send_if_modified(|now| match now {
            None => {
                *now = Some(reason);
                true
            }
            Some(_) => false,
        });
    }
}
