//! The socket shell: the node's one UDP socket on tokio (12-node.md, rules 4–8; 15-link.md,
//! step 4). Async I/O only; the sans-IO `core` never sees it.

use std::io;
use std::net::SocketAddr;
use tokio::net::UdpSocket;

/// The node's one UDP socket: bind, receive, and sends sorted by what the owner loop does
/// next (12-node.md, rules 5, 7, 8).
#[derive(Debug)]
pub struct LinkSocket {
    socket: UdpSocket,
}

/// What a non-blocking send did (12-node.md, rules 5, 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// The datagram went out.
    Done,
    /// The socket is full: hold the datagram and wait for [`LinkSocket::writable`].
    WouldBlock,
    /// Any other error: a lost packet, fed back as `SendFailed` and never to QUIC (FR1).
    Failed(io::ErrorKind),
}

impl LinkSocket {
    /// Binds the socket.
    ///
    /// # Errors
    ///
    /// The OS error when the address cannot bind.
    pub async fn bind(addr: SocketAddr) -> io::Result<Self> {
        Ok(Self {
            socket: UdpSocket::bind(addr).await?,
        })
    }

    /// The bound address (resolves a `:0` bind).
    ///
    /// # Errors
    ///
    /// The OS error when the socket has no address.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Waits for one datagram. Cancel-safe: a cancelled wait reads nothing.
    ///
    /// # Errors
    ///
    /// An ICMP error from an earlier send, or a transient fault.
    pub async fn recv_from(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        self.socket.recv_from(buf).await
    }

    /// One ready datagram, without waiting; `None` when none is ready (12-node.md, rule 6).
    pub fn try_recv_from(&self, buf: &mut [u8]) -> Option<io::Result<(usize, SocketAddr)>> {
        match self.socket.try_recv_from(buf) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => None,
            got => Some(got),
        }
    }

    /// Sends one datagram without waiting.
    pub fn try_send_to(&self, bytes: &[u8], to: SocketAddr) -> Sent {
        match self.socket.try_send_to(bytes, to) {
            Ok(_) => Sent::Done,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Sent::WouldBlock,
            Err(e) => Sent::Failed(e.kind()),
        }
    }

    /// Waits until the socket may take a datagram again (12-node.md, rule 5).
    ///
    /// # Errors
    ///
    /// The OS error of the readiness wait.
    pub async fn writable(&self) -> io::Result<()> {
        self.socket.writable().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A datagram goes out and in on loopback; an empty socket has nothing ready.
    #[tokio::test]
    async fn a_datagram_crosses_loopback() {
        let a = LinkSocket::bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        let b = LinkSocket::bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        let mut buf = [0; 16];
        assert!(b.try_recv_from(&mut buf).is_none(), "nothing sent yet");
        let to = b.local_addr().unwrap();
        // A fresh socket is not known writable until one readiness wait.
        a.writable().await.unwrap();
        assert_eq!(a.try_send_to(&[1, 2, 3], to), Sent::Done);
        let (n, from) = b.recv_from(&mut buf).await.unwrap();
        assert_eq!(
            (buf.get(..n), from),
            (Some(&[1, 2, 3][..]), a.local_addr().unwrap())
        );
    }

    /// A send to an address of the other family fails with its kind, never `WouldBlock`.
    #[tokio::test]
    async fn a_send_error_is_failed_with_its_kind() {
        let a = LinkSocket::bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        a.writable().await.unwrap();
        let got = a.try_send_to(&[1], "[::1]:9".parse().unwrap());
        assert!(matches!(got, Sent::Failed(_)), "got={got:?}");
    }
}
