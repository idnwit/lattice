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

pub(crate) const fn handle_connection(tx: CommandSender, ticket: ConnTicket) -> QuicConn {
    QuicConn::new(tx, ticket)
}
