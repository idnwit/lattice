use lattice_reliable_contract::{ReliableError, ReliableRecvStream, ReliableSendStream};
use tokio::sync::{mpsc, oneshot};

use crate::signal::CloseSignal;

/// Writes buffered per stream direction before `write_all` waits.
///
/// Each `write_all` call queues one chunk, so the bound counts writes, not
/// bytes. A full queue backpressures the writer until the reader drains it.
pub const STREAM_QUEUE_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendState {
    Open,
    Finished,
    Reset,
}

/// End marker one send half delivers to its reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Finished,
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EndState {
    Open,
    Finished,
    Reset,
    Dropped,
}

/// Write half of one in-memory bidirectional stream.
///
/// `finish` sends a graceful end marker; `reset` aborts the direction so the
/// reader fails `Closed` before any bytes still buffered. Dropping an open half
/// delivers the buffered bytes, then fails the reader `Closed`.
#[derive(Debug)]
pub struct MemorySendStream {
    data: Option<mpsc::Sender<Vec<u8>>>,
    end: Option<oneshot::Sender<End>>,
    state: SendState,
    closed: CloseSignal,
}

/// Read half of one in-memory bidirectional stream.
#[derive(Debug)]
pub struct MemoryRecvStream {
    data: mpsc::Receiver<Vec<u8>>,
    end: oneshot::Receiver<End>,
    end_state: EndState,
    pending: Vec<u8>,
    pos: usize,
    closed: CloseSignal,
}

/// One end's halves of a stream.
pub(crate) type StreamPair = (MemorySendStream, MemoryRecvStream);

/// Builds one bidirectional stream: the first pair is the opener's, the
/// second the acceptor's.
pub(crate) fn stream_pair(closed: &CloseSignal) -> (StreamPair, StreamPair) {
    let (a_send, b_recv) = direction(closed);
    let (b_send, a_recv) = direction(closed);
    ((a_send, a_recv), (b_send, b_recv))
}

fn direction(closed: &CloseSignal) -> (MemorySendStream, MemoryRecvStream) {
    let (data_tx, data_rx) = mpsc::channel(STREAM_QUEUE_LEN);
    let (finish_tx, finish_rx) = oneshot::channel();
    let send = MemorySendStream {
        data: Some(data_tx),
        end: Some(finish_tx),
        state: SendState::Open,
        closed: closed.clone(),
    };
    let recv = MemoryRecvStream {
        data: data_rx,
        end: finish_rx,
        end_state: EndState::Open,
        pending: Vec::new(),
        pos: 0,
        closed: closed.clone(),
    };
    (send, recv)
}

impl MemorySendStream {
    fn ensure_open(&self) -> Result<(), ReliableError> {
        if self.state != SendState::Open || self.closed.is_closed() {
            return Err(ReliableError::Closed);
        }
        Ok(())
    }

    /// Sends the end marker before dropping the data sender, so the reader
    /// always sees the marker once the data queue reports closed.
    fn send_end(&mut self, end: End) {
        if let Some(marker) = self.end.take() {
            // A dropped reader cannot observe the marker; ending a direction
            // nobody reads is still a clean local end.
            match marker.send(end) {
                Ok(()) | Err(_) => {}
            }
        }
        self.data = None;
    }
}

impl ReliableSendStream for MemorySendStream {
    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), ReliableError> {
        self.ensure_open()?;
        if bytes.is_empty() {
            return Ok(());
        }
        let data = self.data.as_ref().ok_or(ReliableError::Closed)?;
        tokio::select! {
            biased;
            () = self.closed.wait() => Err(ReliableError::Closed),
            sent = data.send(bytes.to_vec()) => sent.map_err(|_| ReliableError::Closed),
        }
    }

    fn finish(&mut self) -> Result<(), ReliableError> {
        self.ensure_open()?;
        self.send_end(End::Finished);
        self.state = SendState::Finished;
        Ok(())
    }

    fn reset(&mut self) -> Result<(), ReliableError> {
        self.ensure_open()?;
        self.send_end(End::Reset);
        self.state = SendState::Reset;
        Ok(())
    }
}

impl MemoryRecvStream {
    fn observe_end(&mut self) {
        if self.end_state != EndState::Open {
            return;
        }
        self.end_state = match self.end.try_recv() {
            Ok(End::Finished) => EndState::Finished,
            Ok(End::Reset) => EndState::Reset,
            Err(oneshot::error::TryRecvError::Empty) => EndState::Open,
            Err(oneshot::error::TryRecvError::Closed) => EndState::Dropped,
        };
    }

    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, ReliableError> {
        let chunk = tokio::select! {
            biased;
            () = self.closed.wait() => return Err(ReliableError::Closed),
            chunk = self.data.recv() => chunk,
        };
        if chunk.is_some() {
            return Ok(chunk);
        }
        // The writer finishes or aborts before dropping its data sender.
        self.observe_end();
        match self.end_state {
            EndState::Finished => Ok(None),
            EndState::Open | EndState::Reset | EndState::Dropped => Err(ReliableError::Closed),
        }
    }

    fn copy_pending(&mut self, buf: &mut [u8]) -> usize {
        let rest = self.pending.get(self.pos..).unwrap_or_default();
        let len = rest.len().min(buf.len());
        if let (Some(dst), Some(src)) = (buf.get_mut(..len), rest.get(..len)) {
            dst.copy_from_slice(src);
        }
        self.pos = self.pos.saturating_add(len);
        len
    }
}

impl ReliableRecvStream for MemoryRecvStream {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, ReliableError> {
        if buf.is_empty() {
            return Ok(Some(0));
        }
        self.observe_end();
        if self.end_state == EndState::Reset || self.closed.is_closed() {
            return Err(ReliableError::Closed);
        }
        if self.pos >= self.pending.len() {
            match self.next_chunk().await? {
                Some(chunk) => {
                    self.pending = chunk;
                    self.pos = 0;
                }
                None => return Ok(None),
            }
        }
        Ok(Some(self.copy_pending(buf)))
    }
}
