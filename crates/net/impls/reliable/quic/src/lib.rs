#![doc = include_str!("../README.md")]

mod command;
mod conn;
mod conn_state;
mod core;
mod identity;
mod signal;
mod streams;
mod tls;
mod transport;

pub use command::WakeFn;
pub use conn::QuicConn;
pub use identity::{
    ALPN, HANDSHAKE_TIMEOUT, IDLE_TIMEOUT, KEEPALIVE_INTERVAL, MAX_STREAMS, QuicIdentity,
    REDIAL_INTERVAL, SignFn,
};
pub use streams::{QuicRecvStream, QuicSendStream};
pub use transport::{ReliableQuic, ReliableQuicHandle};

use crate::command::CommandSender;
use crate::command::ConnTicket;
use lattice_link_contract::{NodeId, PeerName};

/// What the owner learns about pairing, taken with
/// [`ReliableQuic::poll_pairing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingEvent {
    /// A peer proved the open invite; the link pinned it.
    Accepted {
        /// Peer identity.
        peer: NodeId,
        /// The name the peer sent.
        name: PeerName,
    },
    /// After a peer answered this node's proof, a new connection to it is
    /// established.
    Connected {
        /// Peer identity.
        peer: NodeId,
    },
}

pub(crate) const fn handle_connection(tx: CommandSender, ticket: ConnTicket) -> QuicConn {
    QuicConn::new(tx, ticket)
}
