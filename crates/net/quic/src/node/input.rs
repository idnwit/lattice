//! What crosses the `Node` boundary besides the shared messages: inputs and outputs
//! (12-node.md, Node).

use crate::msg::{CallId, Cmd, ConnKey, ReadItem, Shown, Signal, Value};
use bytes::BytesMut;
use lattice_link::RelayStatus;
use quinn_proto::StreamId;
use std::net::SocketAddr;

/// Application close code of `CloseReason::Refused` (01-transport.md, Transport trait).
pub(crate) const CLOSE_REFUSED: quinn_proto::VarInt = quinn_proto::VarInt::from_u32(1);

/// Application close code of an inbound connection whose TLS key is not its link peer's
/// (15-link.md, rule 16): the dialer reports `transport.identity_mismatch`.
pub(crate) const CLOSE_IDENTITY: quinn_proto::VarInt = quinn_proto::VarInt::from_u32(2);

/// The generic close: shutdown, `CloseReason::Done`, a connection no handle holds.
pub(crate) const CLOSE_GENERIC: quinn_proto::VarInt = quinn_proto::VarInt::from_u32(0);

/// One input to [`super::Node::handle`] (12-node.md, rule 1 table).
#[derive(Debug)]
pub(crate) enum Input {
    /// One UDP datagram read.
    Datagram { from: SocketAddr, bytes: BytesMut },
    /// A handle's request; `id` names its reply.
    Command { id: CallId, cmd: Cmd },
    /// A handle's close or drop signal, or a receive half's room (rules 17, 18, 20).
    Signal(Signal),
    /// `deadline()` passed.
    Timer,
    /// The per-node change counter moved (rule 19): the link's `NetworkChanged`.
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
    /// The next chunk, end or error of a receive half, within its credit (rule 17).
    Read {
        conn: ConnKey,
        stream: StreamId,
        item: ReadItem,
    },
    /// The receive half's credit ran out: the loop waits for room in its channel and
    /// answers with `Signal::ReadRoom` (rule 17).
    ReadFull { conn: ConnKey, stream: StreamId },
    /// New status value for the connection (rule 12).
    Publish { conn: ConnKey, shown: Shown },
    /// `Node` forgot the connection: its handles are gone and quinn-proto drained it.
    Forget { conn: ConnKey },
    /// Every relay registration's status changed, the home relay first (rule 19).
    Relays(Vec<RelayStatus>),
    /// The loop ends (rule 22).
    Exit,
}
