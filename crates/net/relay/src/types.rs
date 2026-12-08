use bytes::Bytes;
use std::net::SocketAddr;

/// Peer identity capability required by the relay protocol.
///
/// Implementors must expose one canonical byte encoding and accept exactly the
/// byte encodings they produce. The wire codec length-prefixes those bytes, so
/// implementations may use fixed-length or variable-length identities.
pub trait RelayPeerId: AsRef<[u8]> + for<'a> TryFrom<&'a [u8]> + Clone + Ord + 'static {}

impl<T> RelayPeerId for T where T: AsRef<[u8]> + for<'a> TryFrom<&'a [u8]> + Clone + Ord + 'static {}

/// One outbound relay datagram action for a caller-owned transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayTransmit {
    to: SocketAddr,
    bytes: Bytes,
}

impl RelayTransmit {
    /// Creates a datagram action for `to`.
    #[must_use]
    pub fn new(to: SocketAddr, bytes: Bytes) -> Self {
        Self { to, bytes }
    }

    /// Destination endpoint.
    #[must_use]
    pub fn to(&self) -> SocketAddr {
        self.to
    }

    /// Datagram bytes.
    #[must_use]
    pub fn bytes(&self) -> &Bytes {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transmit_exposes_endpoint_and_bytes() {
        let to: SocketAddr = "127.0.0.1:7400".parse().unwrap();
        let action = RelayTransmit::new(to, Bytes::from_static(b"x"));
        assert_eq!(action.to(), to, "case=to");
        assert_eq!(action.bytes().as_ref(), b"x", "case=bytes");
    }

    #[test]
    fn fixed_size_arrays_are_relay_peer_ids() {
        fn assert_peer<T: RelayPeerId>() {}
        assert_peer::<[u8; 32]>();
    }
}
