use std::array::TryFromSliceError;
use std::fmt;
use std::str::FromStr;

/// A peer identity key used by the link contract.
///
/// Canonical text form (CX-11): exactly 64 lowercase hexadecimal characters,
/// a one-to-one encoding of the 32 public-key bytes. No cryptographic curve
/// validation happens here; that belongs to the crypto implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId([u8; 32]);

impl NodeId {
    /// Wraps exactly 32 identity bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Canonical lowercase hex text form: exactly 64 characters.
    #[must_use]
    pub fn to_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for byte in self.0 {
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        out
    }

    /// Parses the canonical text form.
    ///
    /// Rejects wrong lengths, uppercase hex, and non-hex characters (CX-11).
    pub fn from_hex(text: &str) -> Result<Self, NodeIdHexError> {
        if text.len() != 64 {
            return Err(NodeIdHexError::InvalidLength { len: text.len() });
        }
        let mut bytes = [0_u8; 32];
        for (index, pair) in text.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let high = hex_value(pair[0], index * 2)?;
            let low = hex_value(pair[1], index * 2 + 1)?;
            bytes[index] = (high << 4) | low;
        }
        Ok(Self(bytes))
    }
}

fn hex_value(byte: u8, index: usize) -> Result<u8, NodeIdHexError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Err(NodeIdHexError::UppercaseHex { index }),
        _ => Err(NodeIdHexError::NonHex { index }),
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for NodeId {
    type Err = NodeIdHexError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::from_hex(text)
    }
}

/// `NodeId` canonical-text decoding failures (CX-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NodeIdHexError {
    /// The text is not exactly 64 characters long.
    #[error("node id hex must be exactly 64 characters, got {len}")]
    InvalidLength {
        /// The actual byte length.
        len: usize,
    },
    /// The text uses uppercase hex characters; canonical form is lowercase.
    #[error("node id hex must be lowercase (uppercase at index {index})")]
    UppercaseHex {
        /// Byte index of the first uppercase character.
        index: usize,
    },
    /// The text contains a character outside `[0-9a-fA-F]`.
    #[error("node id hex contains a non-hex character at index {index}")]
    NonHex {
        /// Byte index of the first non-hex character.
        index: usize,
    },
}

impl NodeIdHexError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidLength { .. } => "node_id.invalid_length",
            Self::UppercaseHex { .. } => "node_id.uppercase_hex",
            Self::NonHex { .. } => "node_id.non_hex",
        }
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

/// Per-peer connection state exposed upward (CX-10).
///
/// State is read-only and informational; it never gates `send`, which accepts
/// datagrams in every state (CX-26). `state` and `path` return no value for a
/// peer with no installed runtime state (CX-48).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerState {
    /// No traffic confirmed yet; initiation is in progress.
    Connecting,
    /// Traffic confirmed within the freshness window.
    Up,
    /// Pongs on the selected chain are missing beyond the stall threshold.
    Stalled,
    /// No traffic confirmed for the lost timeout, or no usable chain exists.
    Lost,
}

impl PeerState {
    /// Stable machine-readable state code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Connecting => "peer.connecting",
            Self::Up => "peer.up",
            Self::Stalled => "peer.stalled",
            Self::Lost => "peer.lost",
        }
    }
}

/// Whether the peer's selected chain traverses a relay.
///
/// Derived from whether the selected chain traverses a relay; read-only,
/// never a control input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// The selected chain reaches the peer's own endpoint.
    Direct,
    /// The selected chain traverses a relay.
    Relayed,
}

impl PathKind {
    /// Stable machine-readable path code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Direct => "path.direct",
            Self::Relayed => "path.relayed",
        }
    }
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

    #[test]
    fn node_id_hex_roundtrip() {
        let mut bytes = [0_u8; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let node = NodeId::from_bytes(bytes);
        let hex = node.to_hex();
        assert_eq!(hex.len(), 64, "case=len");
        assert_eq!(
            hex, "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
            "case=canonical"
        );
        assert_eq!(
            NodeId::from_hex(&hex).expect("valid hex"),
            node,
            "case=from_hex"
        );
        assert_eq!(node.to_string(), hex, "case=display");
        assert_eq!(
            hex.parse::<NodeId>().expect("valid hex"),
            node,
            "case=from_str"
        );
    }

    #[test]
    fn node_id_hex_rejects_wrong_length() {
        for len in [0_usize, 1, 63, 65, 128] {
            let text = "a".repeat(len);
            assert_eq!(
                NodeId::from_hex(&text),
                Err(NodeIdHexError::InvalidLength { len }),
                "case=len_{len}"
            );
        }
    }

    #[test]
    fn node_id_hex_rejects_uppercase() {
        // [0xab; 32] encodes as lowercase "abab…"; uppercase one character.
        let mut hex = NodeId::from_bytes([0xab; 32]).to_hex();
        assert!(NodeId::from_hex(&hex).is_ok(), "case=lowercase_ok");
        hex.replace_range(1..2, "B");
        assert_eq!(
            NodeId::from_hex(&hex),
            Err(NodeIdHexError::UppercaseHex { index: 1 }),
            "case=uppercase"
        );
        let all_upper = hex.to_uppercase();
        assert!(matches!(
            NodeId::from_hex(&all_upper),
            Err(NodeIdHexError::UppercaseHex { .. }),
        ));
        // An uppercase character that is not a hex digit is non-hex.
        let mut non_hex_upper = "0".repeat(64);
        non_hex_upper.replace_range(0..1, "G");
        assert_eq!(
            NodeId::from_hex(&non_hex_upper),
            Err(NodeIdHexError::NonHex { index: 0 }),
            "case=uppercase_non_hex"
        );
    }

    #[test]
    fn node_id_hex_rejects_non_hex() {
        let mut hex = "0".repeat(64);
        hex.replace_range(10..11, "g");
        assert_eq!(
            NodeId::from_hex(&hex),
            Err(NodeIdHexError::NonHex { index: 10 }),
            "case=non_hex"
        );
        hex.replace_range(10..11, "/");
        assert_eq!(
            NodeId::from_hex(&hex),
            Err(NodeIdHexError::NonHex { index: 10 }),
            "case=slash"
        );
    }

    #[test]
    fn peer_state_and_path_kind_codes_are_stable() {
        assert_eq!(
            PeerState::Connecting.code(),
            "peer.connecting",
            "case=connecting"
        );
        assert_eq!(PeerState::Up.code(), "peer.up", "case=up");
        assert_eq!(PeerState::Stalled.code(), "peer.stalled", "case=stalled");
        assert_eq!(PeerState::Lost.code(), "peer.lost", "case=lost");
        assert_eq!(PathKind::Direct.code(), "path.direct", "case=direct");
        assert_eq!(PathKind::Relayed.code(), "path.relayed", "case=relayed");
    }

    #[test]
    fn node_id_hex_error_codes_are_stable() {
        assert_eq!(
            NodeIdHexError::InvalidLength { len: 3 }.code(),
            "node_id.invalid_length",
            "case=invalid_length"
        );
        assert_eq!(
            NodeIdHexError::UppercaseHex { index: 0 }.code(),
            "node_id.uppercase_hex",
            "case=uppercase_hex"
        );
        assert_eq!(
            NodeIdHexError::NonHex { index: 0 }.code(),
            "node_id.non_hex",
            "case=non_hex"
        );
    }
}
