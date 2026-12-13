//! Inbound accept streams of the node README's inbound accept contract.
//!
//! Each stream keeps its in-flight accept future across cancellation, so a
//! dropped `next` call never loses a connection or a stream (item 6). There
//! is no queue here: backpressure is the transport's own bounds (item 7).

use crate::conn::NodeConn;
use lattice_link_contract::NodeId;
use lattice_reliable_contract::CloseReason;
use lattice_reliable_quic::{QuicConn, QuicRecvStream, QuicSendStream, ReliableQuicHandle};
use lattice_rpc::{RpcConn, RpcError, RpcPeer};
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;

type Pending<T> = Pin<Box<dyn Future<Output = Result<T, RpcError>> + Send>>;

/// One inbound call or channel on an accepted connection.
pub type NodeIncoming = lattice_rpc::Incoming<QuicSendStream, QuicRecvStream>;

/// The node's single stream of authenticated inbound connections.
pub struct Incoming {
    transport: ReliableQuicHandle,
    pins: BTreeSet<NodeId>,
    pending: Option<Pending<(NodeId, RpcConn<QuicConn>)>>,
    ended: bool,
}

impl Incoming {
    pub(crate) const fn new(transport: ReliableQuicHandle, pins: BTreeSet<NodeId>) -> Self {
        Self {
            transport,
            pins,
            pending: None,
            ended: false,
        }
    }

    /// Next authenticated inbound connection with its verified peer.
    ///
    /// Only startup-pinned peers are yielded (SM-10, RL-7); connectivity
    /// already drops others (CX-42), and any that reached here would be
    /// closed as refused. `None` ends the stream: after shutdown (RL-25) or
    /// after any accept failure, which is never retried. Cancel-safe.
    pub async fn next(&mut self) -> Option<(NodeId, NodeConn)> {
        while !self.ended {
            let transport = &self.transport;
            let pending = self.pending.get_or_insert_with(|| {
                let rpc = RpcPeer::new(transport.clone());
                Box::pin(async move { rpc.accept().await })
            });
            let accepted = pending.as_mut().await;
            self.pending = None;
            match accepted {
                Ok((peer, conn)) if self.pins.contains(&peer) => {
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
    pending: Option<Pending<NodeIncoming>>,
    ended: bool,
}

impl NodeConnIncoming {
    pub(crate) const fn new(conn: QuicConn) -> Self {
        Self {
            conn,
            pending: None,
            ended: false,
        }
    }

    /// Next inbound call or channel.
    ///
    /// A call's method name is readable before its request (RPC-26). `None`
    /// ends the stream after any accept failure, which is never retried.
    /// Cancel-safe.
    pub async fn next(&mut self) -> Option<NodeIncoming> {
        if self.ended {
            return None;
        }
        let conn = &self.conn;
        let pending = self.pending.get_or_insert_with(|| {
            let rpc = RpcConn::new(conn.clone());
            Box::pin(async move { rpc.accept().await })
        });
        let accepted = pending.as_mut().await;
        self.pending = None;
        match accepted {
            Ok(incoming) => Some(incoming),
            Err(_) => {
                self.ended = true;
                None
            }
        }
    }
}
