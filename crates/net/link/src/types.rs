use std::array::TryFromSliceError;
use std::net::SocketAddr;

/// A peer identity key used by the link contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId([u8; 32]);

impl NodeId {
    /// Wraps exactly 32 identity bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl AsRef<[u8]> for NodeId {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl TryFrom<&[u8]> for NodeId {
    type Error = TryFromSliceError;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let bytes: &[u8; 32] = bytes.try_into()?;
        Ok(Self::from_bytes(*bytes))
    }
}

/// How a peer can be reached initially.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contact {
    /// Reach the peer through a relay endpoint.
    Relay {
        /// The relay endpoint.
        relay: SocketAddr,
    },
    /// Reach the peer at a direct endpoint.
    Direct {
        /// The peer endpoint.
        addr: SocketAddr,
    },
    /// Use every path the engine knows or can discover.
    Auto,
}

/// A call identifier allocated by the peer-link engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CallId(u64);

impl CallId {
    /// Creates an id from a monotonically increasing integer.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The integer value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Peer-link health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkStatus {
    /// A peer session is being established.
    Connecting,
    /// A peer session is established and at least one path is live.
    Connected,
    /// No live path is currently known.
    Stalled,
    /// The peer link is closed.
    Closed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_id_byte_conversions_roundtrip() {
        let node = NodeId::from_bytes([7; 32]);
        assert_eq!(node.as_ref(), &[7; 32], "case=as_ref");
        assert_eq!(
            NodeId::try_from(node.as_ref()).expect("valid node bytes"),
            node,
            "case=roundtrip"
        );
        assert!(
            NodeId::try_from(&[0_u8; 31][..]).is_err(),
            "case=invalid_len"
        );
    }
}
