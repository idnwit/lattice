//! Stream handles (12-node.md, rules 17–18).

use super::{IfDropped, call, into_done};
use crate::msg::{Cmd, ConnKey, ReadItem};
use crate::owner::{CmdTx, StreamParts};
use bytes::Bytes;
use lattice_transport::{RecvStream, SendStream, TransportError};
use quinn_proto::StreamId;
use tokio::sync::{mpsc, oneshot};

/// The two halves of a new bi stream.
pub(super) fn streams(p: StreamParts) -> (QuicSend, QuicRecv) {
    let send = QuicSend {
        conn: p.conn,
        id: p.id,
        cmd: p.cmd,
        ended: Some(p.ended),
    };
    let recv = QuicRecv {
        reads: p.reads,
        leftover: Bytes::new(),
        done: None,
    };
    (send, recv)
}

/// Send half of a bi stream. `finish` ends the stream cleanly after the writes the owner
/// holds; a drop without it resets the stream (rule 18).
#[derive(Debug)]
pub struct QuicSend {
    conn: ConnKey,
    id: StreamId,
    cmd: CmdTx,
    ended: Option<oneshot::Sender<()>>,
}

impl SendStream for QuicSend {
    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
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
        into_done(call(&self.cmd, cmd, IfDropped::Run).await?)
    }

    fn finish(&mut self) -> Result<(), TransportError> {
        let ended = self.ended.take().ok_or(TransportError::Closed)?;
        // A gone owner closed the stream already.
        ended.send(()).ok();
        Ok(())
    }
}

/// Receive half of a bi stream. The owner pushes its reads on a bounded channel, so
/// `read` is a channel receive: cancel-safe, and bytes left over stay in the handle
/// (rule 17). Its drop closes the channel, which the owner sees.
#[derive(Debug)]
pub struct QuicRecv {
    reads: mpsc::Receiver<ReadItem>,
    leftover: Bytes,
    /// The end or error once read: every later `read` returns it again.
    done: Option<Result<Option<usize>, TransportError>>,
}

impl QuicRecv {
    /// Copies leftover bytes into `buf`.
    fn give(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.leftover.len());
        let head = self.leftover.split_to(n);
        if let Some(dst) = buf.get_mut(..n) {
            dst.copy_from_slice(&head);
        }
        n
    }
}

impl RecvStream for QuicRecv {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TransportError> {
        if !self.leftover.is_empty() {
            return Ok(Some(self.give(buf)));
        }
        if let Some(done) = &self.done {
            return done.clone();
        }
        if buf.is_empty() {
            return Ok(Some(0));
        }
        // A closed channel: the owner exited or forgot the stream.
        let item = self
            .reads
            .recv()
            .await
            .unwrap_or(Err(TransportError::Closed));
        match item {
            Ok(Some(bytes)) => {
                self.leftover = bytes;
                Ok(Some(self.give(buf)))
            }
            Ok(None) => self.done.insert(Ok(None)).clone(),
            Err(e) => self.done.insert(Err(e)).clone(),
        }
    }
}
