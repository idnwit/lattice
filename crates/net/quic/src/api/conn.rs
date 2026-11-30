//! The connection handle (12-node.md, rules 12, 18 and 20).

use super::stream::streams;
use super::{IfDropped, call};
use crate::msg::{Cmd, ConnKey, Shown, Value};
use crate::owner::{Call, CmdTx, ConnParts};
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_transport::{CloseReason, Conn, LinkStatus, PathInfo, TransportError};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

/// What every clone of one connection handle shares.
#[derive(Debug)]
struct ConnShared {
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

/// One connection to a peer. Clones share the close latch and the drop signal; each has
/// its own status receiver (rule 12).
#[derive(Debug)]
pub struct QuicConn {
    shared: Arc<ConnShared>,
    status: watch::Receiver<Shown>,
}

impl Clone for QuicConn {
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

impl QuicConn {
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

    /// The peer's NodeId.
    pub(super) fn peer(&self) -> NodeId {
        self.shared.peer
    }

    async fn stream_call(
        &self,
        cmd: Cmd,
    ) -> Result<(super::QuicSend, super::QuicRecv), TransportError> {
        match call(&self.shared.cmd, cmd, IfDropped::Run).await? {
            Value::Stream(r) => r.map(streams),
            _ => Err(TransportError::Closed),
        }
    }
}

impl Conn for QuicConn {
    type Send = super::QuicSend;
    type Recv = super::QuicRecv;

    async fn open_bi(&self) -> Result<(Self::Send, Self::Recv), TransportError> {
        let conn = self.shared.key;
        self.stream_call(Cmd::OpenBi { conn }).await
    }

    /// Not cancel-safe: a cancelled call drops the stream it took, which then ends
    /// (rule 17).
    async fn accept_bi(&self) -> Result<(Self::Send, Self::Recv), TransportError> {
        let conn = self.shared.key;
        self.stream_call(Cmd::AcceptBi { conn }).await
    }

    /// A full command channel is loss, like a lost UDP datagram (rule 19).
    fn send_datagram(&self, bytes: Bytes) -> Result<(), TransportError> {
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
    async fn recv_datagram(&self) -> Result<Bytes, TransportError> {
        let conn = self.shared.key;
        match call(&self.shared.cmd, Cmd::RecvDatagram { conn }, IfDropped::Run).await? {
            Value::Datagram(r) => r,
            _ => Err(TransportError::Closed),
        }
    }

    fn path(&self) -> PathInfo {
        self.status.borrow().link.path()
    }

    fn remote_id(&self) -> NodeId {
        self.shared.peer
    }

    /// Sets the close latch, only while unset: never blocks (rule 18).
    fn close(&self, reason: CloseReason) {
        self.shared.close.send_if_modified(|now| match now {
            None => {
                *now = Some(reason);
                true
            }
            Some(_) => false,
        });
    }

    /// The next status; the end once the connection ended (rule 12). Cancel-safe: the
    /// receiver keeps what it saw, so a value sent while no call waits is not lost.
    async fn status_changed(&mut self) -> Result<LinkStatus, TransportError> {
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
}
