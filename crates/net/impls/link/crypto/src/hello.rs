use lattice_link_contract::{
    MAX_PAIR_NAME_BYTES, NodeId, PAIRING_SECRET_BYTES, PairingProof, PairingSecret, PeerName,
};

/// Length of the encoded hello payload in bytes: NodeId 32, boot 8, counter 4,
/// session index 4.
pub(crate) const HELLO_LEN: usize = 48;
/// The optional pairing block before its name: secret 16, name length 1.
const PROOF_HEAD_LEN: usize = PAIRING_SECRET_BYTES + 1;
/// Longest encoded hello.
pub(crate) const MAX_HELLO_LEN: usize = HELLO_LEN + PROOF_HEAD_LEN + MAX_PAIR_NAME_BYTES;

/// Whether `len` is the length of an encoded hello: without the pairing block,
/// or with one.
pub(crate) const fn is_hello_len(len: usize) -> bool {
    len == HELLO_LEN || (len >= HELLO_LEN + PROOF_HEAD_LEN && len <= MAX_HELLO_LEN)
}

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
    pairing: Option<PairingProof>,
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
            pairing: None,
        }
    }

    /// The same hello with a pairing secret and name (PAIR-64, PAIR-79).
    #[must_use]
    pub const fn with_pairing(mut self, pairing: Option<PairingProof>) -> Self {
        self.pairing = pairing;
        self
    }

    /// The pairing secret and name, if the initiator sent them.
    #[must_use]
    pub const fn pairing(&self) -> Option<PairingProof> {
        self.pairing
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

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(MAX_HELLO_LEN);
        out.extend_from_slice(self.node.as_ref());
        out.extend_from_slice(&self.boot.to_be_bytes());
        out.extend_from_slice(&self.counter.to_be_bytes());
        out.extend_from_slice(&self.session_index.to_be_bytes());
        if let Some(pairing) = self.pairing {
            let name = pairing.name.as_str().as_bytes();
            out.extend_from_slice(pairing.secret.as_bytes());
            // A `PeerName` is at most 64 bytes.
            out.push(u8::try_from(name.len()).unwrap_or(0));
            out.extend_from_slice(name);
        }
        out
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let (node, rest) = bytes.split_first_chunk::<32>()?;
        let (boot, rest) = rest.split_first_chunk::<8>()?;
        let (counter, rest) = rest.split_first_chunk::<4>()?;
        let (index, rest) = rest.split_first_chunk::<4>()?;
        let session_index = u32::from_be_bytes(*index);
        if session_index == 0 {
            return None;
        }
        let pairing = match rest {
            [] => None,
            block => Some(decode_proof(block)?),
        };
        Some(Self {
            node: NodeId::from_bytes(*node),
            boot: u64::from_be_bytes(*boot),
            counter: u32::from_be_bytes(*counter),
            session_index,
            pairing,
        })
    }
}

/// The pairing block, which must take exactly the rest of the hello.
fn decode_proof(block: &[u8]) -> Option<PairingProof> {
    let (secret, rest) = block.split_first_chunk::<PAIRING_SECRET_BYTES>()?;
    let (&len, name) = rest.split_first()?;
    if usize::from(len) != name.len() {
        return None;
    }
    let name = PeerName::new(std::str::from_utf8(name).ok()?)?;
    Some(PairingProof {
        secret: PairingSecret::from_bytes(*secret),
        name,
    })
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

    fn proof(name: &str) -> PairingProof {
        PairingProof {
            secret: PairingSecret::from_bytes([0x5a; 16]),
            name: PeerName::new(name).expect("test name"),
        }
    }

    #[test]
    fn a_pairing_hello_round_trips_at_every_name_length() {
        let node = NodeId::from_bytes([3; 32]);
        for len in [0, 1, 63, 64] {
            let name = "n".repeat(len);
            let hello = Hello::new(node, 1, 2, 3).with_pairing(Some(proof(&name)));
            let bytes = hello.encode();
            assert_eq!(bytes.len(), 65 + len, "case=len");
            assert!(is_hello_len(bytes.len()), "case=valid_len");
            assert_eq!(Hello::decode(&bytes), Some(hello), "case={len}");
            assert!(!format!("{hello:?}").contains("90, 90"), "case=redacted");
        }
    }

    #[test]
    fn only_an_exact_pairing_block_decodes() {
        let node = NodeId::from_bytes([3; 32]);
        let plain = Hello::new(node, 1, 2, 3).encode();
        let full = Hello::new(node, 1, 2, 3)
            .with_pairing(Some(proof("ab")))
            .encode();
        for cut in plain.len() + 1..full.len() {
            assert_eq!(Hello::decode(&full[..cut]), None, "case=cut {cut}");
        }
        let trailing = [full.as_slice(), b"x"].concat();
        assert_eq!(Hello::decode(&trailing), None, "case=trailing");
        for (case, byte) in [("control", b'\n'), ("not_utf8", 0xff)] {
            let mut bad = full.clone();
            if let Some(last) = bad.last_mut() {
                *last = byte;
            }
            assert_eq!(Hello::decode(&bad), None, "case={case}");
        }
        let long = [plain.as_slice(), &[0; 16], &[65], &[b'a'; 65]].concat();
        assert_eq!(Hello::decode(&long), None, "case=long_name");
    }

    proptest::proptest! {
        #[test]
        fn arbitrary_bytes_never_panic_and_decoded_hellos_re_encode(
            bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..160)
        ) {
            if let Some(hello) = Hello::decode(&bytes) {
                proptest::prop_assert_eq!(hello.encode(), bytes);
            }
        }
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
