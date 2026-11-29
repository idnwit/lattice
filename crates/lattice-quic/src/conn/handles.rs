//! `Conn` and stream handles over either backend.

use crate::handle::{NodeConn, NodeRecv, NodeSend};
use crate::socket::MagicSocket;
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_transport::{CloseReason, Conn, PathInfo, RecvStream, SendStream, TransportError};
use std::sync::Arc;

/// Maps a quinn-proto connection error to the transport's.
pub(crate) fn conn_err(e: quinn::ConnectionError) -> TransportError {
    use quinn::ConnectionError as E;
    match e {
        E::TimedOut => TransportError::Unreachable,
        E::ApplicationClosed(ref close) if close.error_code == crate::node::CLOSE_REFUSED => {
            TransportError::Refused
        }
        E::LocallyClosed | E::ApplicationClosed(_) | E::ConnectionClosed(_) | E::Reset => {
            TransportError::Closed
        }
        E::VersionMismatch | E::TransportError(_) | E::CidsExhausted => {
            TransportError::Io(e.to_string())
        }
    }
}

/// One connection to a peer.
#[derive(Debug, Clone)]
pub struct QuicConn(ConnKind);

#[derive(Debug, Clone)]
enum ConnKind {
    /// Relay mode until M2.14(c).
    Quinn {
        inner: quinn::Connection,
        remote: NodeId,
        /// The socket that knows the active path.
        socket: Arc<MagicSocket>,
    },
    Node(NodeConn),
}

impl QuicConn {
    pub(super) fn quinn(
        inner: quinn::Connection,
        remote: NodeId,
        socket: Arc<MagicSocket>,
    ) -> Self {
        Self(ConnKind::Quinn {
            inner,
            remote,
            socket,
        })
    }

    pub(super) fn node(conn: NodeConn) -> Self {
        Self(ConnKind::Node(conn))
    }
}

impl Conn for QuicConn {
    type Send = QuicSend;
    type Recv = QuicRecv;

    async fn open_bi(&self) -> Result<(QuicSend, QuicRecv), TransportError> {
        match &self.0 {
            ConnKind::Quinn { inner, .. } => {
                let (tx, rx) = inner.open_bi().await.map_err(conn_err)?;
                Ok((QuicSend(SendKind::Quinn(tx)), QuicRecv(RecvKind::Quinn(rx))))
            }
            ConnKind::Node(c) => c.open_bi().await.map(node_streams),
        }
    }

    async fn accept_bi(&self) -> Result<(QuicSend, QuicRecv), TransportError> {
        match &self.0 {
            ConnKind::Quinn { inner, .. } => {
                let (tx, rx) = inner.accept_bi().await.map_err(conn_err)?;
                Ok((QuicSend(SendKind::Quinn(tx)), QuicRecv(RecvKind::Quinn(rx))))
            }
            ConnKind::Node(c) => c.accept_bi().await.map(node_streams),
        }
    }

    fn send_datagram(&self, bytes: Bytes) -> Result<(), TransportError> {
        use quinn::SendDatagramError as E;
        match &self.0 {
            ConnKind::Quinn { inner, .. } => inner.send_datagram(bytes).map_err(|e| match e {
                E::TooLarge => TransportError::DatagramTooLarge,
                E::ConnectionLost(e) => conn_err(e),
                E::UnsupportedByPeer | E::Disabled => TransportError::Io(e.to_string()),
            }),
            ConnKind::Node(c) => c.send_datagram(bytes),
        }
    }

    async fn recv_datagram(&self) -> Result<Bytes, TransportError> {
        match &self.0 {
            ConnKind::Quinn { inner, .. } => inner.read_datagram().await.map_err(conn_err),
            ConnKind::Node(c) => c.recv_datagram().await,
        }
    }

    fn path(&self) -> PathInfo {
        match &self.0 {
            ConnKind::Quinn {
                inner,
                remote,
                socket,
            } => PathInfo::new(socket.path_of(*remote), inner.rtt()),
            ConnKind::Node(c) => c.path(),
        }
    }

    fn remote_id(&self) -> NodeId {
        match &self.0 {
            ConnKind::Quinn { remote, .. } => *remote,
            ConnKind::Node(c) => c.remote_id(),
        }
    }

    fn close(&self, reason: CloseReason) {
        use crate::node::{CLOSE_GENERIC, CLOSE_REFUSED};
        match (&self.0, reason) {
            (ConnKind::Quinn { inner, .. }, CloseReason::Refused) => {
                inner.close(CLOSE_REFUSED, b"refused");
            }
            (ConnKind::Quinn { inner, .. }, CloseReason::Done) => {
                inner.close(CLOSE_GENERIC, b"done")
            }
            (ConnKind::Node(c), _) => c.close(reason),
        }
    }
}

fn node_streams((tx, rx): (NodeSend, NodeRecv)) -> (QuicSend, QuicRecv) {
    (QuicSend(SendKind::Node(tx)), QuicRecv(RecvKind::Node(rx)))
}

/// Send half of a bi stream.
#[derive(Debug)]
pub struct QuicSend(SendKind);

#[derive(Debug)]
enum SendKind {
    Quinn(quinn::SendStream),
    Node(NodeSend),
}

impl SendStream for QuicSend {
    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        match &mut self.0 {
            SendKind::Quinn(s) => s.write_all(bytes).await.map_err(|e| match e {
                quinn::WriteError::ConnectionLost(e) => conn_err(e),
                _ => TransportError::Closed,
            }),
            SendKind::Node(s) => s.write_all(bytes).await,
        }
    }

    fn finish(&mut self) -> Result<(), TransportError> {
        match &mut self.0 {
            SendKind::Quinn(s) => s.finish().map_err(|_| TransportError::Closed),
            SendKind::Node(s) => s.finish(),
        }
    }
}

/// Receive half of a bi stream.
#[derive(Debug)]
pub struct QuicRecv(RecvKind);

#[derive(Debug)]
enum RecvKind {
    Quinn(quinn::RecvStream),
    Node(NodeRecv),
}

impl RecvStream for QuicRecv {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TransportError> {
        match &mut self.0 {
            RecvKind::Quinn(s) => s.read(buf).await.map_err(|e| match e {
                quinn::ReadError::ConnectionLost(e) => conn_err(e),
                _ => TransportError::Closed,
            }),
            RecvKind::Node(s) => s.read(buf).await,
        }
    }
}
