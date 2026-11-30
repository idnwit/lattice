//! The channel ends a handle is made of: the command channel, the reply, and the parts
//! of a transport, a connection and a stream (12-node.md, rules 16–20).

use crate::msg::{Cmd, ConnKey, ReadItem, Shown, Value};
use lattice_key::NodeId;
use lattice_transport::{CloseReason, RelayStatus};
use quinn_proto::StreamId;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

/// One request to the owner loop. `reply: None` is fire and forget.
#[derive(Debug)]
pub(crate) struct Call {
    pub(crate) cmd: Cmd,
    pub(crate) reply: Option<oneshot::Sender<Reply>>,
    /// Closes when the caller's future is dropped: the command's work stops.
    pub(crate) cancel: Option<oneshot::Receiver<()>>,
}

/// The command channel's send end.
pub(crate) type CmdTx = mpsc::Sender<Call>;

/// The watches the owner loop writes for a transport (rule 19).
#[derive(Debug)]
pub(crate) struct RelayWatches {
    /// Every registration's status, the home relay first.
    pub(crate) all: watch::Receiver<Vec<RelayStatus>>,
    /// The home registration's status; `None` in direct-only mode.
    pub(crate) home: Option<watch::Receiver<RelayStatus>>,
}

/// Everything the transport handle is built from.
#[derive(Debug)]
pub(crate) struct TransportParts {
    pub(crate) cmd: CmdTx,
    pub(crate) local_id: NodeId,
    pub(crate) local_addr: SocketAddr,
    /// The per-node change counter (rule 19).
    pub(crate) network: watch::Sender<u64>,
    pub(crate) relays: RelayWatches,
    /// Dropped with the transport: its drop signal (rule 20).
    pub(crate) dropped: oneshot::Sender<()>,
}

/// A reply as a handle receives it.
pub(crate) type Reply = Value<ConnParts, StreamParts>;

/// Everything a new connection handle is built from.
#[derive(Debug)]
pub(crate) struct ConnParts {
    pub(crate) key: ConnKey,
    pub(crate) peer: NodeId,
    pub(crate) cmd: CmdTx,
    pub(crate) close: Arc<watch::Sender<Option<CloseReason>>>,
    pub(crate) status: watch::Receiver<Shown>,
    pub(crate) datagram_max: usize,
    /// Sent on the last drop with the latch value; dropped unsent, it is a drop too.
    pub(crate) dropped: oneshot::Sender<Option<CloseReason>>,
}

/// Everything the two halves of a new bi stream are built from.
#[derive(Debug)]
pub(crate) struct StreamParts {
    pub(crate) conn: ConnKey,
    pub(crate) id: StreamId,
    pub(crate) cmd: CmdTx,
    /// The send half's end signal: sent by `finish`, dropped unsent by a drop.
    pub(crate) ended: oneshot::Sender<()>,
    /// The receive half's pushed reads; its drop closes the channel (rule 17).
    pub(crate) reads: mpsc::Receiver<ReadItem>,
}
