use crate::command::{Command, CommandSender, StreamKey};
use bytes::Bytes;
use lattice_reliable_contract::{ReliableError, ReliableRecvStream, ReliableSendStream};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendState {
    Open,
    Finished,
    Reset,
}

/// Write half of one bidirectional QUIC stream.
#[derive(Debug)]
pub struct QuicSendStream {
    tx: CommandSender,
    key: StreamKey,
    state: SendState,
}

impl QuicSendStream {
    pub(crate) const fn new(tx: CommandSender, key: StreamKey) -> Self {
        Self {
            tx,
            key,
            state: SendState::Open,
        }
    }

    fn ensure_open(&self) -> Result<(), ReliableError> {
        match self.state {
            SendState::Open => Ok(()),
            SendState::Finished | SendState::Reset => Err(ReliableError::Closed),
        }
    }
}

impl ReliableSendStream for QuicSendStream {
    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), ReliableError> {
        self.ensure_open()?;
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Write {
                stream: self.key,
                bytes: Bytes::copy_from_slice(bytes),
                reply,
            })
            .await
            .map_err(|_| ReliableError::Closed)?;
        rx.await.map_err(|_| ReliableError::Closed)?
    }

    fn finish(&mut self) -> Result<(), ReliableError> {
        self.ensure_open()?;
        self.tx
            .try_send(Command::Finish { stream: self.key })
            .map_err(|_| ReliableError::Closed)?;
        self.state = SendState::Finished;
        Ok(())
    }

    fn reset(&mut self) -> Result<(), ReliableError> {
        self.ensure_open()?;
        self.tx
            .try_send(Command::Reset { stream: self.key })
            .map_err(|_| ReliableError::Closed)?;
        self.state = SendState::Reset;
        Ok(())
    }
}

/// Read half of one bidirectional QUIC stream.
///
/// Reads are cancel-safe: a dropped read keeps its submitted request, and
/// the next read takes that answer first, so no bytes are lost.
#[derive(Debug)]
pub struct QuicRecvStream {
    tx: CommandSender,
    key: StreamKey,
    /// The answer of a read whose future was dropped after submitting it.
    pending: Option<oneshot::Receiver<Result<Option<Bytes>, ReliableError>>>,
    /// Answered bytes a smaller later buffer could not take yet.
    leftover: Bytes,
}

impl QuicRecvStream {
    pub(crate) const fn new(tx: CommandSender, key: StreamKey) -> Self {
        Self {
            tx,
            key,
            pending: None,
            leftover: Bytes::new(),
        }
    }

    /// Copies kept bytes into `buf`; the rest stays kept.
    fn take_leftover(&mut self, buf: &mut [u8]) -> usize {
        let len = self.leftover.len().min(buf.len());
        buf[..len].copy_from_slice(&self.leftover.split_to(len));
        len
    }
}

impl ReliableRecvStream for QuicRecvStream {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, ReliableError> {
        if buf.is_empty() {
            return Ok(Some(0));
        }
        if !self.leftover.is_empty() {
            return Ok(Some(self.take_leftover(buf)));
        }
        if self.pending.is_none() {
            let (reply, rx) = oneshot::channel();
            self.tx
                .send(Command::Read {
                    stream: self.key,
                    len: buf.len(),
                    reply,
                })
                .await
                .map_err(|_| ReliableError::Closed)?;
            self.pending = Some(rx);
        }
        let Some(pending) = self.pending.as_mut() else {
            return Err(ReliableError::Closed);
        };
        let answer = pending.await;
        self.pending = None;
        let Some(bytes) = answer.map_err(|_| ReliableError::Closed)?? else {
            return Ok(None);
        };
        self.leftover = bytes;
        Ok(Some(self.take_leftover(buf)))
    }
}
