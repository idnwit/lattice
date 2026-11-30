//! `Conn` and stream handles over the `Node` owner loop.

use crate::handle::{NodeConn, NodeRecv, NodeSend};
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_transport::{
    CloseReason, Conn, LinkStatus, PathInfo, RecvStream, SendStream, TransportError,
};

/// One connection to a peer.
#[derive(Debug, Clone)]
pub struct QuicConn(NodeConn);

impl QuicConn {
    pub(super) fn node(conn: NodeConn) -> Self {
        Self(conn)
    }
}

impl Conn for QuicConn {
    type Send = QuicSend;
    type Recv = QuicRecv;

    async fn open_bi(&self) -> Result<(QuicSend, QuicRecv), TransportError> {
        self.0.open_bi().await.map(node_streams)
    }

    async fn accept_bi(&self) -> Result<(QuicSend, QuicRecv), TransportError> {
        self.0.accept_bi().await.map(node_streams)
    }

    fn send_datagram(&self, bytes: Bytes) -> Result<(), TransportError> {
        self.0.send_datagram(bytes)
    }

    async fn recv_datagram(&self) -> Result<Bytes, TransportError> {
        self.0.recv_datagram().await
    }

    fn path(&self) -> PathInfo {
        self.0.path()
    }

    fn remote_id(&self) -> NodeId {
        self.0.remote_id()
    }

    fn close(&self, reason: CloseReason) {
        self.0.close(reason);
    }

    async fn status_changed(&mut self) -> Result<LinkStatus, TransportError> {
        self.0.status_changed().await
    }
}

fn node_streams((tx, rx): (NodeSend, NodeRecv)) -> (QuicSend, QuicRecv) {
    (QuicSend(tx), QuicRecv(rx))
}

/// Send half of a bi stream.
#[derive(Debug)]
pub struct QuicSend(NodeSend);

impl SendStream for QuicSend {
    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        self.0.write_all(bytes).await
    }

    fn finish(&mut self) -> Result<(), TransportError> {
        self.0.finish()
    }
}

/// Receive half of a bi stream.
#[derive(Debug)]
pub struct QuicRecv(NodeRecv);

impl RecvStream for QuicRecv {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TransportError> {
        self.0.read(buf).await
    }
}
