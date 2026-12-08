use crate::types::RelayPeerId;
use bytes::Bytes;

const REGISTER: u8 = 0x01;
const SEND: u8 = 0x02;
const RECV: u8 = 0x03;

/// Relay wire decode errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RelayWireError {
    /// The frame is too short or truncated.
    #[error("malformed relay frame")]
    Malformed,
    /// The frame type is unknown.
    #[error("unknown relay frame type")]
    UnknownType,
    /// The peer identity bytes are invalid for the selected peer type.
    #[error("invalid relay peer identity")]
    InvalidPeer,
}

impl RelayWireError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Malformed => "relay_wire.malformed",
            Self::UnknownType => "relay_wire.unknown_type",
            Self::InvalidPeer => "relay_wire.invalid_peer",
        }
    }
}

/// Minimal relay frame used by the greenfield walking skeleton.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayFrame<P> {
    /// Register this peer at the relay.
    Register {
        /// Peer identity.
        peer: P,
    },
    /// Ask the relay to forward payload to a peer.
    Send {
        /// Destination peer.
        to: P,
        /// Opaque ciphertext or payload bytes.
        payload: Bytes,
    },
    /// Relayed payload from a peer.
    Recv {
        /// Source peer according to the relay registration.
        from: P,
        /// Opaque payload bytes.
        payload: Bytes,
    },
}

impl<P: RelayPeerId> RelayFrame<P> {
    /// Encodes the frame.
    #[must_use]
    pub fn encode(&self) -> Bytes {
        match self {
            Self::Register { peer } => encode_peer_only(REGISTER, peer),
            Self::Send { to, payload } => encode_peer_payload(SEND, to, payload),
            Self::Recv { from, payload } => encode_peer_payload(RECV, from, payload),
        }
    }

    /// Decodes one frame. Unknown trailing bytes are rejected.
    pub fn decode(bytes: &[u8]) -> Result<Self, RelayWireError> {
        let Some((kind, rest)) = bytes.split_first() else {
            return Err(RelayWireError::Malformed);
        };
        match *kind {
            REGISTER => {
                let (peer, rest) = decode_peer(rest)?;
                if !rest.is_empty() {
                    return Err(RelayWireError::Malformed);
                }
                Ok(Self::Register { peer })
            }
            SEND => {
                decode_peer_payload(rest).map(|(peer, payload)| Self::Send { to: peer, payload })
            }
            RECV => decode_peer_payload(rest).map(|(peer, payload)| Self::Recv {
                from: peer,
                payload,
            }),
            _ => Err(RelayWireError::UnknownType),
        }
    }
}

fn encode_peer_only<P: AsRef<[u8]> + ?Sized>(kind: u8, peer: &P) -> Bytes {
    let peer = peer.as_ref();
    let mut out = Vec::with_capacity(1 + 4 + peer.len());
    out.push(kind);
    out.extend_from_slice(&u32::try_from(peer.len()).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(peer);
    Bytes::from(out)
}

fn encode_peer_payload<P: AsRef<[u8]> + ?Sized>(kind: u8, peer: &P, payload: &Bytes) -> Bytes {
    let peer = peer.as_ref();
    let mut out = Vec::with_capacity(1 + 4 + peer.len() + 4 + payload.len());
    out.push(kind);
    out.extend_from_slice(&u32::try_from(peer.len()).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(peer);
    out.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(payload);
    Bytes::from(out)
}

fn decode_peer<P: RelayPeerId>(bytes: &[u8]) -> Result<(P, &[u8]), RelayWireError> {
    let (len, rest) = bytes
        .split_first_chunk::<4>()
        .ok_or(RelayWireError::Malformed)?;
    let len = usize::try_from(u32::from_be_bytes(*len)).map_err(|_| RelayWireError::Malformed)?;
    if rest.len() < len {
        return Err(RelayWireError::Malformed);
    }
    let (peer_bytes, rest) = rest.split_at(len);
    let peer = P::try_from(peer_bytes).map_err(|_| RelayWireError::InvalidPeer)?;
    Ok((peer, rest))
}

fn decode_peer_payload<P: RelayPeerId>(bytes: &[u8]) -> Result<(P, Bytes), RelayWireError> {
    let (peer, rest) = decode_peer(bytes)?;
    let (len, payload) = rest
        .split_first_chunk::<4>()
        .ok_or(RelayWireError::Malformed)?;
    let len = usize::try_from(u32::from_be_bytes(*len)).map_err(|_| RelayWireError::Malformed)?;
    if payload.len() != len {
        return Err(RelayWireError::Malformed);
    }
    Ok((peer, Bytes::copy_from_slice(payload)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(byte: u8) -> [u8; 32] {
        [byte; 32]
    }

    #[test]
    fn frames_roundtrip_and_errors_are_stable() {
        for frame in [
            RelayFrame::Register { peer: peer(1) },
            RelayFrame::Send {
                to: peer(2),
                payload: Bytes::from_static(b"x"),
            },
            RelayFrame::Recv {
                from: peer(3),
                payload: Bytes::from_static(b"y"),
            },
        ] {
            assert_eq!(
                RelayFrame::decode(&frame.encode()).unwrap(),
                frame,
                "case=roundtrip"
            );
        }
        assert_eq!(
            RelayFrame::<[u8; 32]>::decode(&[]).unwrap_err(),
            RelayWireError::Malformed
        );
        assert_eq!(RelayWireError::Malformed.code(), "relay_wire.malformed");
        assert_eq!(
            RelayFrame::<[u8; 32]>::decode(&[0xff]).unwrap_err(),
            RelayWireError::UnknownType
        );
        assert_eq!(
            RelayWireError::UnknownType.code(),
            "relay_wire.unknown_type"
        );
    }

    #[test]
    fn invalid_peer_bytes_are_rejected() {
        let mut encoded = RelayFrame::Register { peer: peer(4) }.encode().to_vec();
        encoded[1] = 0;
        encoded[2] = 0;
        encoded[3] = 0;
        encoded[4] = 31;
        encoded.truncate(1 + 4 + 31);
        assert_eq!(
            RelayFrame::<[u8; 32]>::decode(&encoded).unwrap_err(),
            RelayWireError::InvalidPeer,
            "case=invalid_peer"
        );
        assert_eq!(
            RelayWireError::InvalidPeer.code(),
            "relay_wire.invalid_peer"
        );
    }
}
