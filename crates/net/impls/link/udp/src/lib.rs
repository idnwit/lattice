#![doc = include_str!("../README.md")]

use bytes::Bytes;
use lattice_link_contract::{DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit};
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};

/// Nonblocking UDP implementation of raw datagram I/O.
#[derive(Debug)]
pub struct UdpIo {
    socket: UdpSocket,
    local: SocketAddr,
}

impl UdpIo {
    /// Binds a nonblocking UDP socket.
    pub fn bind(addr: SocketAddr) -> Result<Self, LinkIoError> {
        let socket = UdpSocket::bind(addr).map_err(io_error)?;
        socket.set_nonblocking(true).map_err(io_error)?;
        let local = socket.local_addr().map_err(io_error)?;
        Ok(Self { socket, local })
    }
}

impl DatagramIo for UdpIo {
    fn local_addr(&self) -> SocketAddr {
        self.local
    }

    fn try_recv(&mut self) -> Result<Option<DatagramEvent>, LinkIoError> {
        let mut buf = vec![0; 65_535];
        match self.socket.recv_from(&mut buf) {
            Ok((len, from)) => {
                buf.truncate(len);
                Ok(Some(DatagramEvent::Datagram {
                    from,
                    bytes: Bytes::from(buf),
                }))
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(io_error(error)),
        }
    }

    fn try_send(&mut self, transmit: &Transmit) -> Result<SendOutcome, LinkIoError> {
        match self.socket.send_to(transmit.bytes(), transmit.to()) {
            Ok(_) => Ok(SendOutcome::Sent),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(SendOutcome::WouldBlock),
            Err(error) => Err(io_error(error)),
        }
    }
}

fn io_error(error: std::io::Error) -> LinkIoError {
    LinkIoError::Io(error.kind().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn binds_nonblocking_udp_socket() {
        let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut io = UdpIo::bind(bind).expect("bind udp");
        assert_eq!(io.local_addr().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert!(
            io.try_recv().expect("poll empty").is_none(),
            "case=empty_nonblocking"
        );
    }
}
