use bytes::Bytes;
use lattice_link_contract::NodeId;
use lattice_reliable_contract::{CloseReason, ReliableConn, ReliableError};

use crate::streams::{QuicRecvStream, QuicSendStream};

/// Placeholder QUIC connection type for the greenfield skeleton.
#[derive(Debug)]
pub struct QuicConn;

impl ReliableConn for QuicConn {
    type Send = QuicSendStream;
    type Recv = QuicRecvStream;

    async fn open_bi(&self) -> Result<(Self::Send, Self::Recv), ReliableError> {
        Err(ReliableError::Unimplemented)
    }

    async fn accept_bi(&self) -> Result<(Self::Send, Self::Recv), ReliableError> {
        Err(ReliableError::Unimplemented)
    }

    fn remote_id(&self) -> NodeId {
        NodeId::from_bytes([0; 32])
    }

    async fn recv_datagram(&self) -> Result<Bytes, ReliableError> {
        Err(ReliableError::Unimplemented)
    }

    fn close(&self, _reason: CloseReason) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_conn_has_zero_remote_id() {
        let conn = QuicConn;
        assert_eq!(conn.remote_id(), NodeId::from_bytes([0; 32]), "case=remote");
        conn.close(CloseReason::Done);
    }
}
