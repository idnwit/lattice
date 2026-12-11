use lattice_link_contract::NodeId;

/// Length of the encoded hello payload in bytes: NodeId 32, boot 8, counter 4,
/// session index 4.
pub(crate) const HELLO_LEN: usize = 48;

/// Initiator identity, anti-replay data and session index carried inside Noise
/// message one (CX-53).
///
/// The session index is nonzero by contract. The constructor is infallible and does
/// not enforce this; the wire does: `Hello::decode` rejects a zero index, which the
/// responder surfaces as [`crate::NoiseError::Malformed`]. Callers allocate indexes
/// with [`allocate_session_index`], never by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hello {
    node: NodeId,
    boot: u64,
    counter: u32,
    session_index: u32,
}

impl Hello {
    /// Creates a handshake hello payload. `session_index` must be nonzero; a zero
    /// index encodes but is rejected as malformed by every honest responder.
    #[must_use]
    pub const fn new(node: NodeId, boot: u64, counter: u32, session_index: u32) -> Self {
        Self {
            node,
            boot,
            counter,
            session_index,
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

    /// Per-peer nonzero session index the initiator proposes; the responder adopts
    /// it for the session (CX-53).
    #[must_use]
    pub const fn session_index(&self) -> u32 {
        self.session_index
    }

    /// Whether `self` is no newer than `stored` in the same boot: a replay.
    #[must_use]
    pub fn replays(&self, stored: &Self) -> bool {
        self.boot == stored.boot && self.counter <= stored.counter
    }

    pub(crate) fn encode(&self) -> [u8; HELLO_LEN] {
        let mut out = [0; HELLO_LEN];
        let (node, rest) = out.split_at_mut(32);
        let (boot, rest) = rest.split_at_mut(8);
        let (counter, index) = rest.split_at_mut(4);
        node.copy_from_slice(self.node.as_ref());
        boot.copy_from_slice(&self.boot.to_be_bytes());
        counter.copy_from_slice(&self.counter.to_be_bytes());
        index.copy_from_slice(&self.session_index.to_be_bytes());
        out
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let (node, rest) = bytes.split_first_chunk::<32>()?;
        let (boot, rest) = rest.split_first_chunk::<8>()?;
        let (counter, rest) = rest.split_first_chunk::<4>()?;
        let (index, _) = rest.split_first_chunk::<4>()?;
        let session_index = u32::from_be_bytes(*index);
        if session_index == 0 {
            return None;
        }
        Some(Self {
            node: NodeId::from_bytes(*node),
            boot: u64::from_be_bytes(*boot),
            counter: u32::from_be_bytes(*counter),
            session_index,
        })
    }
}

/// Allocates a fresh per-peer session index (CX-54): nonzero, and different from
/// `previous` whenever the u32 space permits — which it always does, since the nonzero
/// u32 space holds more than one value.
///
/// Pure and stateless: the caller supplies entropy as `candidate` (a random u32 in
/// production, a seed in tests) and the index of the peer's immediately preceding
/// session, or zero when there is none. There is no global state; the engine owns the
/// per-peer previous-index memory.
#[must_use]
pub const fn allocate_session_index(candidate: u32, previous: u32) -> u32 {
    // Fold into 1..=u32::MAX: every output is nonzero.
    let mut index = candidate % u32::MAX + 1;
    if index == previous {
        // Step to the next nonzero index, wrapping u32::MAX to 1: always different,
        // since the nonzero space has more than one element.
        index = index % u32::MAX + 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_accessors_are_stable() {
        let node = NodeId::from_bytes([7; 32]);
        let hello = Hello::new(node, 11, 13, 17);
        assert_eq!(hello.node(), node, "case=node");
        assert_eq!(hello.boot(), 11, "case=boot");
        assert_eq!(hello.counter(), 13, "case=counter");
        assert_eq!(hello.session_index(), 17, "case=session index");
    }

    #[test]
    fn hello_encoding_roundtrips() {
        let node = NodeId::from_bytes([3; 32]);
        let hello = Hello::new(node, 0x0102_0304_0506_0708, 0x1122_3344, 0x5566_7788);
        assert_eq!(
            Hello::decode(&hello.encode()),
            Some(hello),
            "case=roundtrip"
        );
        assert_eq!(Hello::decode(&[0; 10]), None, "case=short");
    }

    /// CX-53: a zero session index is malformed on the wire.
    #[test]
    fn a_zero_session_index_never_decodes() {
        let node = NodeId::from_bytes([3; 32]);
        let hello = Hello::new(node, 1, 1, 0);
        assert_eq!(Hello::decode(&hello.encode()), None, "case=zero index");
    }

    #[test]
    fn replay_comparison_is_per_boot() {
        let node = NodeId::from_bytes([4; 32]);
        let older = Hello::new(node, 1, 5, 1);
        let newer = Hello::new(node, 1, 6, 1);
        assert!(older.replays(&newer), "case=older");
        assert!(!newer.replays(&older), "case=newer");
        assert!(!older.replays(&Hello::new(node, 2, 0, 1)), "case=next boot");
    }

    /// CX-54: allocation is nonzero, differs from the previous index, and is pure.
    #[test]
    fn allocation_is_nonzero_and_fresh() {
        for candidate in [0, 1, 7, u32::MAX, u32::MAX - 1] {
            for previous in [0, 1, 7, u32::MAX] {
                let index = allocate_session_index(candidate, previous);
                assert_ne!(index, 0, "case=nonzero candidate={candidate}");
                assert_ne!(index, previous, "case=fresh candidate={candidate}");
                assert_eq!(
                    index,
                    allocate_session_index(candidate, previous),
                    "case=deterministic"
                );
            }
        }
    }
}
