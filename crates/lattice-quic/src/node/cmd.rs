//! What crosses the `Node` boundary: commands, replies, handle signals (12-node.md, Node).

use bytes::{Bytes, BytesMut};
use lattice_key::NodeId;
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::{CloseReason, HomeRelay, LinkStatus, RelayStatus, TransportError};
use quinn_proto::StreamId;
use std::net::SocketAddr;

/// Application close code of `CloseReason::Refused` (01-transport.md, Transport trait).
pub(crate) const CLOSE_REFUSED: quinn_proto::VarInt = quinn_proto::VarInt::from_u32(1);

/// The generic close: shutdown, `CloseReason::Done`, an unclaimed fresh dial.
pub(crate) const CLOSE_GENERIC: quinn_proto::VarInt = quinn_proto::VarInt::from_u32(0);

/// Names one command's reply. The owner loop assigns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CallId(pub(crate) u64);

/// Names one connection for its whole life in `Node`, never reused (quinn-proto reuses
/// its `ConnectionHandle`s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ConnKey(pub(crate) u64);

/// One input to [`super::Node::handle`] (12-node.md, rule 1 table).
#[derive(Debug)]
pub(crate) enum Input {
    /// One UDP datagram read.
    Datagram { from: SocketAddr, bytes: BytesMut },
    /// A handle's request; `id` names its reply.
    Command { id: CallId, cmd: Cmd },
    /// A reply whose handle was gone (rule 17).
    Unclaimed { id: CallId, value: Value },
    /// A handle's close or drop signal (rules 18, 20).
    Signal(Signal),
    /// `deadline()` passed.
    Timer,
    /// The per-node change counter moved (rule 19): `NetCore`'s `NetworkChanged`.
    NetworkChanged,
    /// A pulled transmit failed to send, other than `WouldBlock` (rule 7).
    SendFailed {
        to: SocketAddr,
        kind: std::io::ErrorKind,
    },
}

/// One output of [`super::Node::handle`].
#[derive(Debug)]
pub(crate) enum Output {
    /// Answer to a `Command`.
    Reply { id: CallId, value: Value },
    /// New status value for the connection (rule 12).
    Publish { conn: ConnKey, shown: Shown },
    /// `Node` forgot the connection: its handles are gone and quinn-proto drained it.
    Forget { conn: ConnKey },
    /// Every relay registration's status changed, the home relay first (rule 19).
    Relays(Vec<RelayStatus>),
    /// The loop ends (rule 22).
    Exit,
}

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
    /// `peer` is dialed through its own relay at `addr` with key `relay_id` (D49).
    AddPeerRelay {
        peer: NodeId,
        addr: SocketAddr,
        relay_id: NodeId,
    },
    /// The relay id pinned for the contact `host` (`host:port`) on first contact, for the
    /// life of the node (D54).
    PinOf { host: String },
    /// Pins `pin` for `host`; `None` removes the pin (specs/02-connectivity.md, rule 21a).
    SetPin { host: String, pin: Option<NodeId> },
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
    /// Reads at most `max` bytes.
    Read {
        conn: ConnKey,
        stream: StreamId,
        max: usize,
    },
    /// Sends an unreliable datagram; loss on any failure.
    SendDatagram { conn: ConnKey, bytes: Bytes },
    /// Receives the next datagram.
    RecvDatagram { conn: ConnKey },
    /// Closes every connection and drains (rule 22).
    Shutdown,
}

/// How a connection reply came to be: decides its `Unclaimed` handling (rule 17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// This command dialed it.
    Fresh,
    /// This command joined a dial another caller started.
    Joined,
    /// An open connection was reused (D4).
    Reused,
    /// The peer dialed it.
    Accepted,
}

/// How a stream reply came to be (rule 17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamOrigin {
    /// `open_bi`: reset when unclaimed.
    Opened,
    /// `accept_bi`: back to the head of the queue when unclaimed.
    Accepted,
}

/// A connection given to a handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NewConn {
    pub(crate) key: ConnKey,
    pub(crate) peer: NodeId,
    pub(crate) origin: Origin,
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
    pub(crate) origin: StreamOrigin,
}

/// A reply value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Done(Result<(), TransportError>),
    Conn(Result<NewConn, TransportError>),
    Stream(Result<NewStream, TransportError>),
    Read(Result<Option<Bytes>, TransportError>),
    Datagram(Result<Bytes, TransportError>),
    /// A relay probe's answer; `None`: no relay answered in time.
    Probe(Option<ProbeAnswer>),
    /// A relay id pin.
    Pin(Option<NodeId>),
}

/// A handle's close or drop signal (rules 18, 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    /// The connection's close latch: the first close of any clone.
    Close { conn: ConnKey, reason: CloseReason },
    /// The last clone of one connection handle dropped, with the latch value then.
    ConnDropped {
        conn: ConnKey,
        close: Option<CloseReason>,
    },
    /// The send half finished or dropped: the stream ends cleanly after queued writes.
    SendEnded { conn: ConnKey, stream: StreamId },
    /// The receive half dropped.
    RecvDropped { conn: ConnKey, stream: StreamId },
    /// The transport handle dropped.
    TransportDropped,
    /// The caller of a cancellable command dropped its future (a race leg lost): the
    /// command's work stops (specs/02-connectivity.md, rule 19a step 4).
    Cancelled { call: CallId },
}
