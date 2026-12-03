//! What crosses the module boundaries of the crate: commands, replies, handle signals and
//! the names they use (12-node.md, Node). Every other module may use it; it uses none.

use bytes::Bytes;
use lattice_key::NodeId;
use lattice_link::{HomeRelay, LinkCall, LinkReply};
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::{CloseReason, LinkStatus, TransportError};
use quinn_proto::StreamId;
use std::net::SocketAddr;

/// Chunks a receive half buffers at most: its channel's capacity, and the credit `Node`
/// reads from quinn-proto against (12-node.md, rule 17; proposed).
pub(crate) const READ_CHUNKS: usize = 8;

/// One pushed read: bytes, the end (`None`), or the stream's error.
pub(crate) type ReadItem = Result<Option<Bytes>, TransportError>;

/// Names one command's reply. The owner loop assigns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CallId(pub(crate) u64);

/// Names one connection for its whole life in `Node`, never reused (quinn-proto reuses
/// its `ConnectionHandle`s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ConnKey(pub(crate) u64);

/// A handle's request.
#[derive(Debug)]
pub(crate) enum Cmd {
    /// Records where `peer` listens (direct mode address book).
    AddPeer { peer: NodeId, addr: SocketAddr },
    /// The one connection to `peer` (D4): reused, joined, or dialed at its address.
    Connect { peer: NodeId },
    /// A new connection to `peer` at `addr`, outside the reuse table (dial rule direct leg).
    DialAt { peer: NodeId, addr: SocketAddr },
    /// A new connection to `peer` through the relay `via` (address, id), else through the
    /// home relay, outside the reuse table. Waits for the registration at most `limit`
    /// (dial rule relay leg; 01-transport.md, Connect sequence step 3).
    DialRelay {
        peer: NodeId,
        via: Option<(SocketAddr, NodeId)>,
        limit: std::time::Duration,
    },
    /// Probes whether `at` is a relay, at most `limit` (dial rule relay leg; rule 9).
    Probe {
        at: SocketAddr,
        limit: std::time::Duration,
    },
    /// Moves the home registration (specs/10-settings.md, rule 35).
    SetHome { relay: HomeRelay },
    /// A `LinkHandle` request for the node's `LinkCore` (15-link.md › Handle).
    Link(LinkCall),
    /// The next inbound connection.
    Accept,
    /// Opens a bi stream.
    OpenBi { conn: ConnKey },
    /// Accepts a bi stream the peer opened.
    AcceptBi { conn: ConnKey },
    /// Writes all of `bytes`; the reply comes once quinn-proto took them.
    Write {
        conn: ConnKey,
        stream: StreamId,
        bytes: Bytes,
    },
    /// Sends an unreliable datagram; loss on any failure.
    SendDatagram { conn: ConnKey, bytes: Bytes },
    /// Receives the next datagram.
    RecvDatagram { conn: ConnKey },
    /// Closes every connection and drains (rule 22).
    Shutdown,
}

/// A connection given to a handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NewConn {
    pub(crate) key: ConnKey,
    pub(crate) peer: NodeId,
    pub(crate) link: LinkStatus,
    /// The largest datagram the connection sends now.
    pub(crate) datagram_max: usize,
}

/// A connection's status as its handles see it (rule 12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    /// The last link status.
    pub(crate) link: LinkStatus,
    /// Why the connection ended; set once, kept by every later value.
    pub(crate) ended: Option<TransportError>,
}

/// A bi stream given to a handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NewStream {
    pub(crate) conn: ConnKey,
    pub(crate) id: StreamId,
}

/// A reply value. `Node` answers with `NewConn` and `NewStream`; the owner loop turns
/// them into the channel ends a handle is built from.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Value<C = NewConn, S = NewStream> {
    Done(Result<(), TransportError>),
    Conn(Result<C, TransportError>),
    Stream(Result<S, TransportError>),
    Datagram(Result<Bytes, TransportError>),
    /// A relay probe's answer; `None`: no relay answered in time.
    Probe(Option<ProbeAnswer>),
    /// The `LinkCore`'s answer to a [`Cmd::Link`].
    Link(LinkReply),
}

/// How a send half ended (rule 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendEnd {
    /// `finish`: the stream ends cleanly after the queued writes.
    Finish,
    /// Dropped without `finish`: queued writes are dropped and the stream is reset.
    Reset,
}

/// A handle's close or drop signal, or a receive half's room (rules 17, 18, 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    /// The connection's close latch: the first close of any clone.
    Close { conn: ConnKey, reason: CloseReason },
    /// The last clone of one connection handle dropped, with the latch value then.
    ConnDropped {
        conn: ConnKey,
        close: Option<CloseReason>,
    },
    /// The send half finished or dropped.
    SendEnded {
        conn: ConnKey,
        stream: StreamId,
        end: SendEnd,
    },
    /// The receive half dropped.
    RecvDropped { conn: ConnKey, stream: StreamId },
    /// The receive half's channel has `room` free slots again, after `Node` filled it
    /// (rule 17).
    ReadRoom {
        conn: ConnKey,
        stream: StreamId,
        room: usize,
    },
    /// The transport handle dropped.
    TransportDropped,
    /// The caller of a cancellable command dropped its future (a race leg lost): the
    /// command's work stops (specs/02-connectivity.md, rule 19a step 4).
    Cancelled { call: CallId },
}
