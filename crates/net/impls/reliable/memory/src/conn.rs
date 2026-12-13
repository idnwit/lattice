use lattice_link_contract::NodeId;
use lattice_reliable_contract::{CloseReason, ReliableConn, ReliableError};
use tokio::sync::{mpsc, oneshot, watch};

use crate::broker::{self, AcceptRequest};
use crate::signal::CloseSignal;
use crate::stream::{MemoryRecvStream, MemorySendStream, StreamPair, stream_pair};

/// Streams opened by the peer and not yet accepted before `open_bi` waits.
pub const ACCEPT_BACKLOG: usize = 16;

/// Pending `accept_bi` calls queued toward one end's broker.
const ACCEPT_REQUEST_QUEUE_LEN: usize = 16;

/// One end of an in-process reliable connection.
///
/// Cloning yields another handle to the same end. `close` on either end
/// closes the whole connection: pending and later operations on both ends
/// fail `Closed`. Dropping handles is not a close.
#[derive(Clone, Debug)]
pub struct MemoryConn {
    remote: NodeId,
    peer_incoming: mpsc::Sender<StreamPair>,
    accept_requests: mpsc::Sender<AcceptRequest>,
    close: watch::Sender<bool>,
    closed: CloseSignal,
}

/// Creates a connected pair: the first end is `a` talking to `b`, the second
/// is `b` talking to `a`.
///
/// Spawns one accept-broker thread per end (see the crate README). Fails
/// `Io` only when the OS refuses a thread.
pub fn conn_pair(a: NodeId, b: NodeId) -> Result<(MemoryConn, MemoryConn), ReliableError> {
    let (close, close_rx) = watch::channel(false);
    let closed = CloseSignal::new(close_rx);
    let (a_incoming_tx, a_incoming_rx) = mpsc::channel(ACCEPT_BACKLOG);
    let (b_incoming_tx, b_incoming_rx) = mpsc::channel(ACCEPT_BACKLOG);
    let (a_requests_tx, a_requests_rx) = mpsc::channel(ACCEPT_REQUEST_QUEUE_LEN);
    let (b_requests_tx, b_requests_rx) = mpsc::channel(ACCEPT_REQUEST_QUEUE_LEN);
    broker::spawn(a_requests_rx, a_incoming_rx).map_err(io_error)?;
    broker::spawn(b_requests_rx, b_incoming_rx).map_err(io_error)?;
    let end_a = MemoryConn {
        remote: b,
        peer_incoming: b_incoming_tx,
        accept_requests: a_requests_tx,
        close: close.clone(),
        closed: closed.clone(),
    };
    let end_b = MemoryConn {
        remote: a,
        peer_incoming: a_incoming_tx,
        accept_requests: b_requests_tx,
        close,
        closed,
    };
    Ok((end_a, end_b))
}

fn io_error(error: std::io::Error) -> ReliableError {
    ReliableError::Io(error.to_string())
}

impl MemoryConn {
    fn ensure_open(&self) -> Result<(), ReliableError> {
        if self.closed.is_closed() {
            return Err(ReliableError::Closed);
        }
        Ok(())
    }

    async fn accept_now(&self) -> Result<StreamPair, ReliableError> {
        self.ensure_open()?;
        let mut closed = self.closed.clone();
        let (reply, response) = oneshot::channel();
        tokio::select! {
            biased;
            () = closed.wait() => return Err(ReliableError::Closed),
            sent = self.accept_requests.send(reply) => {
                sent.map_err(|_| ReliableError::Closed)?;
            }
        }
        tokio::select! {
            biased;
            () = closed.wait() => Err(ReliableError::Closed),
            pair = response => pair.map_err(|_| ReliableError::Closed),
        }
    }
}

impl ReliableConn for MemoryConn {
    type Send = MemorySendStream;
    type Recv = MemoryRecvStream;

    async fn open_bi(&self) -> Result<(Self::Send, Self::Recv), ReliableError> {
        self.ensure_open()?;
        let mut closed = self.closed.clone();
        let (local, remote) = stream_pair(&self.closed);
        tokio::select! {
            biased;
            () = closed.wait() => Err(ReliableError::Closed),
            sent = self.peer_incoming.send(remote) => {
                sent.map_err(|_| ReliableError::Closed)?;
                Ok(local)
            }
        }
    }

    async fn accept_bi(&self) -> Result<(Self::Send, Self::Recv), ReliableError> {
        self.accept_now().await
    }

    fn remote_id(&self) -> NodeId {
        self.remote
    }

    fn close(&self, _reason: CloseReason) {
        // The in-memory peer has no close-reason channel; both ends observe
        // the same `Closed` outcome.
        self.close.send_replace(true);
    }
}
