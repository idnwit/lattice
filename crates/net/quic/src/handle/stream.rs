//! Stream handles (12-node.md, rules 17–18).

use super::{Call, CmdTx, Reply, call, into_done};
use crate::node::{Cmd, ConnKey};
use bytes::Bytes;
use lattice_transport::TransportError;
use quinn_proto::StreamId;
use tokio::sync::oneshot;

/// Send half of a bi stream. Its `finish` or drop sends one end signal; the first wins
/// (rule 18). The stream then ends cleanly after the writes the owner holds.
#[derive(Debug)]
pub(crate) struct NodeSend {
    conn: ConnKey,
    id: StreamId,
    cmd: CmdTx,
    ended: Option<oneshot::Sender<()>>,
}

impl NodeSend {
    pub(crate) fn new(conn: ConnKey, id: StreamId, cmd: CmdTx, ended: oneshot::Sender<()>) -> Self {
        Self {
            conn,
            id,
            cmd,
            ended: Some(ended),
        }
    }

    /// Takes back a handle no caller got (rule 17): no end signal follows.
    pub(crate) fn disarm(mut self) {
        self.ended = None;
    }

    pub(crate) async fn write_all(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.ended.is_none() {
            return Err(TransportError::Closed);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        let cmd = Cmd::Write {
            conn: self.conn,
            stream: self.id,
            bytes: Bytes::copy_from_slice(bytes),
        };
        into_done(call(&self.cmd, cmd).await?)
    }

    pub(crate) fn finish(&mut self) -> Result<(), TransportError> {
        let ended = self.ended.take().ok_or(TransportError::Closed)?;
        // A gone owner closed the stream already.
        ended.send(()).ok();
        Ok(())
    }
}

impl Drop for NodeSend {
    fn drop(&mut self) {
        if let Some(ended) = self.ended.take() {
            // A gone owner closed the stream already.
            ended.send(()).ok();
        }
    }
}

/// Receive half of a bi stream. `read` is cancel-safe: the pending reply and the bytes
/// left over stay in the handle, so the owner holds one read at most (rule 17).
#[derive(Debug)]
pub(crate) struct NodeRecv {
    conn: ConnKey,
    id: StreamId,
    cmd: CmdTx,
    pending: Option<oneshot::Receiver<Reply>>,
    leftover: Bytes,
    ended: bool,
    dropped: Option<oneshot::Sender<()>>,
}

impl NodeRecv {
    pub(crate) fn new(
        conn: ConnKey,
        id: StreamId,
        cmd: CmdTx,
        dropped: oneshot::Sender<()>,
    ) -> Self {
        Self {
            conn,
            id,
            cmd,
            pending: None,
            leftover: Bytes::new(),
            ended: false,
            dropped: Some(dropped),
        }
    }

    /// Takes back a handle no caller got (rule 17): no drop signal follows.
    pub(crate) fn disarm(mut self) {
        self.dropped = None;
    }

    /// Copies leftover bytes into `buf`.
    fn give(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.leftover.len());
        let head = self.leftover.split_to(n);
        if let Some(dst) = buf.get_mut(..n) {
            dst.copy_from_slice(&head);
        }
        n
    }

    pub(crate) async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TransportError> {
        if !self.leftover.is_empty() {
            return Ok(Some(self.give(buf)));
        }
        if self.ended {
            return Ok(None);
        }
        if buf.is_empty() {
            return Ok(Some(0));
        }
        let rx = match &mut self.pending {
            Some(rx) => rx,
            None => {
                // `reserve` sends nothing when cancelled; once it returns, the request
                // and its receiver are stored together.
                let permit = self
                    .cmd
                    .reserve()
                    .await
                    .map_err(|_| TransportError::Closed)?;
                let (tx, rx) = oneshot::channel();
                permit.send(Call {
                    cmd: Cmd::Read {
                        conn: self.conn,
                        stream: self.id,
                        max: buf.len(),
                    },
                    reply: Some(tx),
                    cancel: None,
                });
                self.pending.insert(rx)
            }
        };
        let got = rx.await;
        self.pending = None;
        match got {
            Ok(Reply::Read(Ok(Some(bytes)))) => {
                self.leftover = bytes;
                Ok(Some(self.give(buf)))
            }
            Ok(Reply::Read(Ok(None))) => {
                self.ended = true;
                Ok(None)
            }
            Ok(Reply::Read(Err(e))) => Err(e),
            _ => Err(TransportError::Closed),
        }
    }
}

impl Drop for NodeRecv {
    fn drop(&mut self) {
        if let Some(dropped) = self.dropped.take() {
            // A gone owner closed the stream already.
            dropped.send(()).ok();
        }
    }
}
