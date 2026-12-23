//! Inbound accept streams of the node README's inbound accept contract.
//!
//! Each stream keeps its in-flight accept future across cancellation, so a
//! dropped `next` call never loses a connection or a stream (item 6). There
//! is no queue here: backpressure is the transport's own bounds (item 7).

use crate::conn::NodeConn;
use crate::pairing::ConnectedNotice;
use lattice_link_contract::NodeId;
use lattice_reliable_contract::CloseReason;
use lattice_reliable_quic::{QuicConn, QuicRecvStream, QuicSendStream, ReliableQuicHandle};
use lattice_rpc::{RpcConn, RpcError, RpcPeer};
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use tokio::sync::watch;

type Pending<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Bad streams in a row, with no good one between, after which the
/// connection is closed (RPC-39).
pub const MAX_CONSECUTIVE_BAD_STREAMS: u32 = 32;

/// One in-flight future kept across cancellation of the call awaiting it.
///
/// RPC stream accept reads the header after the transport accept, so a fresh
/// future per call would lose a stream whose header read was interrupted.
struct Retained<T> {
    pending: Option<Pending<T>>,
}

impl<T> Retained<T> {
    const fn new() -> Self {
        Self { pending: None }
    }

    /// Awaits the kept future, starting one with `start` only when none is
    /// in flight. Cancel-safe: a dropped call leaves the future kept.
    async fn run(&mut self, start: impl FnOnce() -> Pending<T>) -> T {
        let pending = self.pending.get_or_insert_with(start);
        let output = pending.as_mut().await;
        self.pending = None;
        output
    }
}

/// One inbound call or channel on an accepted connection.
pub type NodeIncoming = lattice_rpc::Incoming<QuicSendStream, QuicRecvStream>;

/// The node's single stream of authenticated inbound connections.
pub struct Incoming {
    transport: ReliableQuicHandle,
    pins: watch::Receiver<BTreeSet<NodeId>>,
    pending: Retained<Result<(NodeId, RpcConn<QuicConn>), RpcError>>,
    ended: bool,
    notice: ConnectedNotice,
}

impl Incoming {
    pub(crate) const fn new(
        transport: ReliableQuicHandle,
        pins: watch::Receiver<BTreeSet<NodeId>>,
        notice: ConnectedNotice,
    ) -> Self {
        Self {
            transport,
            pins,
            pending: Retained::new(),
            ended: false,
            notice,
        }
    }

    /// Next authenticated inbound connection with its verified peer.
    ///
    /// Only peers in the owner's current pin set are yielded (SM-10, RL-7);
    /// that set contains startup pins and every successfully applied live pin.
    /// Connectivity already drops others (CX-42), and any that reached here
    /// would be closed as refused. `None` ends the stream: after shutdown
    /// (RL-25) or after any accept failure, which is never retried.
    /// Cancel-safe.
    pub async fn next(&mut self) -> Option<(NodeId, NodeConn)> {
        while !self.ended {
            let rpc = RpcPeer::new(self.transport.clone());
            let accepted = self
                .pending
                .run(|| Box::pin(async move { rpc.accept().await }))
                .await;
            match accepted {
                Ok((peer, conn)) if self.pins.borrow().contains(&peer) => {
                    self.notice.connected(peer);
                    return Some((peer, NodeConn::new(conn)));
                }
                Ok((_peer, conn)) => conn.close(CloseReason::Refused),
                Err(_) => self.ended = true,
            }
        }
        None
    }
}

/// Single stream of inbound calls and channels on one connection.
pub struct NodeConnIncoming {
    conn: QuicConn,
    pending: Retained<Result<NodeIncoming, RpcError>>,
    ended: bool,
}

impl NodeConnIncoming {
    pub(crate) const fn new(conn: QuicConn) -> Self {
        Self {
            conn,
            pending: Retained::new(),
            ended: false,
        }
    }

    /// Next inbound call or channel.
    ///
    /// A call's method name is readable before its request (RPC-26). A bad
    /// stream is skipped (RPC-38). `None` ends the stream after a connection
    /// failure, which is never retried, or after
    /// [`MAX_CONSECUTIVE_BAD_STREAMS`] bad streams in a row (RPC-39).
    /// Cancel-safe.
    pub async fn next(&mut self) -> Option<NodeIncoming> {
        if self.ended {
            return None;
        }
        let rpc = RpcConn::new(self.conn.clone());
        let accepted = self.pending.run(|| Box::pin(accept_good_stream(rpc))).await;
        match accepted {
            Ok(incoming) => Some(incoming),
            Err(_) => {
                self.ended = true;
                None
            }
        }
    }
}

/// The next stream with a valid header; an error ends the connection's
/// accepting.
async fn accept_good_stream(rpc: RpcConn<QuicConn>) -> Result<NodeIncoming, RpcError> {
    let mut bad = 0;
    loop {
        // Failing here is the connection; failing below is one stream.
        let stream = rpc.accept_stream().await?;
        match stream.read_header().await {
            Ok(incoming) => return Ok(incoming),
            Err(error) => {
                bad += 1;
                if bad >= MAX_CONSECUTIVE_BAD_STREAMS {
                    rpc.close(CloseReason::Refused);
                    return Err(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll, Waker};
    use tokio::sync::oneshot;

    fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
        future.poll(&mut Context::from_waker(Waker::noop()))
    }

    /// A two-step accept, like a transport accept then a header read: the
    /// first step's value is consumed before the second step completes.
    fn two_step(first: oneshot::Receiver<u8>, second: oneshot::Receiver<u8>) -> Pending<(u8, u8)> {
        Box::pin(async move {
            let a = first.await.unwrap_or(0);
            let b = second.await.unwrap_or(0);
            (a, b)
        })
    }

    #[test]
    fn a_cancelled_run_keeps_the_partly_done_future() {
        let mut retained = Retained::new();
        let (first_tx, first) = oneshot::channel();
        let (second_tx, second) = oneshot::channel();
        first_tx.send(7).expect("first step ready");
        {
            let mut call = Box::pin(retained.run(|| two_step(first, second)));
            assert!(
                poll_once(call.as_mut()).is_pending(),
                "case=mid_second_step"
            );
        }
        second_tx.send(9).expect("second step ready");
        let (_unused_tx, fresh_first) = oneshot::channel();
        let (_unused_tx2, fresh_second) = oneshot::channel();
        let mut call = Box::pin(retained.run(|| two_step(fresh_first, fresh_second)));
        assert_eq!(
            poll_once(call.as_mut()),
            Poll::Ready((7, 9)),
            "case=first_step_value_kept"
        );
    }
}
