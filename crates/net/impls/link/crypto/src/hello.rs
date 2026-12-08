use lattice_link_contract::NodeId;

/// Initiator identity and anti-replay data carried inside Noise message one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hello {
    node: NodeId,
    boot: u64,
    counter: u32,
}

impl Hello {
    /// Creates a handshake hello payload.
    #[must_use]
    pub const fn new(node: NodeId, boot: u64, counter: u32) -> Self {
        Self {
            node,
            boot,
            counter,
        }
    }

    /// Initiator node identity.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }

    /// Random boot identifier.
    #[must_use]
    pub const fn boot(&self) -> u64 {
        self.boot
    }

    /// Per-boot handshake counter.
    #[must_use]
    pub const fn counter(&self) -> u32 {
        self.counter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_accessors_are_stable() {
        let node = NodeId::from_bytes([7; 32]);
        let hello = Hello::new(node, 11, 13);
        assert_eq!(hello.node(), node, "case=node");
        assert_eq!(hello.boot(), 11, "case=boot");
        assert_eq!(hello.counter(), 13, "case=counter");
    }
}
