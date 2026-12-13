//! `DatagramIo` over one tokio UDP socket, for the relay event loop.

use bytes::Bytes;
use lattice_link_contract::{DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit};
use std::io::ErrorKind;
use std::net::SocketAddr;
use tokio::net::UdpSocket;

/// Largest UDP payload, so no datagram is ever cut.
const RECV_BUFFER_BYTES: usize = 65_535;

/// Nonblocking datagram I/O over a tokio socket; readiness comes from [`TokioUdp::socket`].
#[derive(Debug)]
pub(crate) struct TokioUdp {
    socket: UdpSocket,
    local: SocketAddr,
    buf: Box<[u8]>,
}

impl TokioUdp {
    /// Binds `listen`. Must run inside a tokio runtime with I/O enabled.
    pub(crate) async fn bind(listen: SocketAddr) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(listen).await?;
        let local = socket.local_addr()?;
        Ok(Self {
            socket,
            local,
            buf: vec![0; RECV_BUFFER_BYTES].into_boxed_slice(),
        })
    }

    /// The socket, to await readiness on.
    pub(crate) const fn socket(&self) -> &UdpSocket {
        &self.socket
    }
}

impl DatagramIo for TokioUdp {
    fn local_addr(&self) -> SocketAddr {
        self.local
    }

    fn try_recv(&mut self) -> Result<Option<DatagramEvent>, LinkIoError> {
        loop {
            match self.socket.try_recv_from(&mut self.buf) {
                Ok((len, from)) => {
                    let bytes = Bytes::copy_from_slice(self.buf.get(..len).unwrap_or_default());
                    return Ok(Some(DatagramEvent::Datagram { from, bytes }));
                }
                // Readiness is cleared: the loop waits for the next datagram.
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(None),
                // ICMP feedback about one earlier send: it concerns that peer only (RB-13).
                Err(error) if is_peer_feedback(error.kind()) => {}
                Err(error) => return Err(LinkIoError::Io(error.kind().to_string())),
            }
        }
    }

    fn try_send(&mut self, transmit: &Transmit) -> Result<SendOutcome, LinkIoError> {
        match self.socket.try_send_to(transmit.bytes(), transmit.to()) {
            Ok(_) => Ok(SendOutcome::Sent),
            Err(error) => {
                // A send that fails for one destination affects only that request (RB-13):
                // it is ordinary UDP loss, reported as `WouldBlock`, never a loop failure.
                tracing::debug!(to = %transmit.to(), kind = %error.kind(), "relay send dropped");
                Ok(SendOutcome::WouldBlock)
            }
        }
    }
}

fn is_peer_feedback(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionReset
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkUnreachable
    )
}
