mod coding;
#[cfg(test)]
mod tests;

use crate::types::{RELAY_NONCE_BYTES, RELAY_SIGNATURE_BYTES, RelayPeerId};
use bytes::Bytes;
use coding::{
    decode_endpoint, decode_exact, decode_final_bytes, decode_len_bytes, decode_peer, decode_u32,
    exact, push_endpoint, push_len_bytes,
};
use std::net::SocketAddr;

const CONNECT_HELLO: u8 = 0x01;
const CONNECT_CHALLENGE: u8 = 0x02;
const CONNECT_PROOF: u8 = 0x03;
const CONNECT_ACCEPT: u8 = 0x04;
const CONNECT_REJECT: u8 = 0x05;
const DISCOVER: u8 = 0x06;
const DISCOVERY: u8 = 0x07;
const FORWARD: u8 = 0x08;
const DELIVER: u8 = 0x09;
const REFRESH: u8 = 0x0A;
const FOUND: u8 = 1;
const NOT_FOUND: u8 = 0;
const IPV4: u8 = 4;
const IPV6: u8 = 6;

/// Why a relay rejected a connect proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectRejectReason {
    /// The challenge is unknown, expired, already consumed, or the signature
    /// failed verification (CX-50). One class on purpose: distinct answers
    /// would leak which challenges are live.
    InvalidProof,
    /// The bounded registration table has no room for a new registration.
    NoCapacity,
}

/// Discovery outcome for a target peer on one relay connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryResult {
    /// The target is live and reachable through this connection-scoped id.
    Found {
        /// Connection-scoped destination id.
        conn_id: u32,
    },
    /// The target has no live registration known to the relay.
    NotFound,
}

/// Relay wire decode errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RelayWireError {
    /// The frame is too short, truncated, or has trailing bytes.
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

/// One relay-protocol datagram.
///
/// `ConnectHello`/`ConnectChallenge`/`ConnectProof` are the only
/// identity-authenticating exchange. `Forward` and `Deliver` payload bytes are
/// opaque and copied verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayFrame<P> {
    /// Connect-hello: a peer asks the relay for a connect challenge (CX-12).
    ConnectHello {
        /// Claimed peer identity. Nothing is authenticated yet.
        peer: P,
    },
    /// The relay's fresh random single-use challenge nonce.
    ConnectChallenge {
        /// Exactly 32 bytes (`RELAY_NONCE_BYTES`).
        nonce: [u8; RELAY_NONCE_BYTES],
    },
    /// Connect proof: the challenge nonce plus its ed25519 signature (CX-12).
    ConnectProof {
        /// Claimed peer identity.
        peer: P,
        /// The exact challenge nonce bytes echoed back.
        nonce: [u8; RELAY_NONCE_BYTES],
        /// Exactly 64 bytes (`RELAY_SIGNATURE_BYTES`) over the CX-12 preimage.
        signature: [u8; RELAY_SIGNATURE_BYTES],
    },
    /// Connect accepted; the id and observed endpoint are scoped to this relay connection.
    ConnectAccept {
        /// Relay-assigned live registration id.
        conn_id: u32,
        /// Sender endpoint observed by the relay.
        observed: SocketAddr,
    },
    /// Connect rejected before any registration was installed.
    ConnectReject {
        /// Rejection class.
        reason: ConnectRejectReason,
    },
    /// Ask whether `target` has a live registration.
    Discover {
        /// Target peer identity.
        target: P,
    },
    /// Discovery reply, echoing the target to correlate datagrams.
    Discovery {
        /// Target peer identity from the request.
        target: P,
        /// Connection-scoped discovery result.
        result: DiscoveryResult,
    },
    /// Forward request by destination connection id.
    Forward {
        /// Destination connection-scoped id.
        dest_conn_id: u32,
        /// Opaque payload bytes.
        payload: Bytes,
    },
    /// Delivery toward a receiver, annotated with the source connection id.
    Deliver {
        /// Source connection-scoped id.
        source_conn_id: u32,
        /// Opaque payload bytes copied verbatim.
        payload: Bytes,
    },
    /// Lightweight registration refresh that keeps `conn_id` stable.
    Refresh {
        /// Registration id being refreshed.
        conn_id: u32,
    },
}

impl<P: RelayPeerId> RelayFrame<P> {
    /// Encodes the frame.
    #[must_use]
    pub fn encode(&self) -> Bytes {
        let mut out = Vec::new();
        match self {
            Self::ConnectHello { peer } => {
                out.push(CONNECT_HELLO);
                push_len_bytes(&mut out, peer.as_ref());
            }
            Self::ConnectChallenge { nonce } => {
                out.push(CONNECT_CHALLENGE);
                out.extend_from_slice(nonce);
            }
            Self::ConnectProof {
                peer,
                nonce,
                signature,
            } => {
                out.push(CONNECT_PROOF);
                push_len_bytes(&mut out, peer.as_ref());
                out.extend_from_slice(nonce);
                out.extend_from_slice(signature);
            }
            Self::ConnectAccept { conn_id, observed } => {
                out.push(CONNECT_ACCEPT);
                out.extend_from_slice(&conn_id.to_be_bytes());
                push_endpoint(&mut out, *observed);
            }
            Self::ConnectReject { reason } => {
                out.push(CONNECT_REJECT);
                out.push(match reason {
                    ConnectRejectReason::InvalidProof => 1,
                    ConnectRejectReason::NoCapacity => 2,
                });
            }
            Self::Discover { target } => {
                out.push(DISCOVER);
                push_len_bytes(&mut out, target.as_ref());
            }
            Self::Discovery { target, result } => encode_discovery(&mut out, target, *result),
            Self::Forward {
                dest_conn_id,
                payload,
            } => encode_conn_payload(&mut out, FORWARD, *dest_conn_id, payload),
            Self::Deliver {
                source_conn_id,
                payload,
            } => encode_conn_payload(&mut out, DELIVER, *source_conn_id, payload),
            Self::Refresh { conn_id } => {
                out.push(REFRESH);
                out.extend_from_slice(&conn_id.to_be_bytes());
            }
        }
        Bytes::from(out)
    }

    /// Decodes one frame. Unknown trailing bytes are rejected.
    pub fn decode(bytes: &[u8]) -> Result<Self, RelayWireError> {
        let Some((kind, rest)) = bytes.split_first() else {
            return Err(RelayWireError::Malformed);
        };
        match *kind {
            CONNECT_HELLO => {
                let (peer, rest) = decode_peer(rest)?;
                exact(rest)?;
                Ok(Self::ConnectHello { peer })
            }
            CONNECT_CHALLENGE => {
                let (nonce, rest) = decode_exact::<RELAY_NONCE_BYTES>(rest)?;
                exact(rest)?;
                Ok(Self::ConnectChallenge { nonce })
            }
            CONNECT_PROOF => decode_connect_proof(rest),
            CONNECT_ACCEPT => decode_connect_accept(rest),
            CONNECT_REJECT => decode_connect_reject(rest),
            DISCOVER => {
                let (target, rest) = decode_peer(rest)?;
                exact(rest)?;
                Ok(Self::Discover { target })
            }
            DISCOVERY => decode_discovery(rest),
            FORWARD => {
                let (dest_conn_id, rest) = decode_u32(rest)?;
                let payload = decode_final_bytes(rest)?;
                Ok(Self::Forward {
                    dest_conn_id,
                    payload,
                })
            }
            DELIVER => {
                let (source_conn_id, rest) = decode_u32(rest)?;
                let payload = decode_final_bytes(rest)?;
                Ok(Self::Deliver {
                    source_conn_id,
                    payload,
                })
            }
            REFRESH => {
                let (conn_id, rest) = decode_u32(rest)?;
                exact(rest)?;
                Ok(Self::Refresh { conn_id })
            }
            _ => Err(RelayWireError::UnknownType),
        }
    }
}

fn encode_discovery<P: RelayPeerId>(out: &mut Vec<u8>, target: &P, result: DiscoveryResult) {
    out.push(DISCOVERY);
    push_len_bytes(out, target.as_ref());
    match result {
        DiscoveryResult::Found { conn_id } => {
            out.push(FOUND);
            out.extend_from_slice(&conn_id.to_be_bytes());
        }
        DiscoveryResult::NotFound => out.push(NOT_FOUND),
    }
}

fn encode_conn_payload(out: &mut Vec<u8>, kind: u8, conn_id: u32, payload: &[u8]) {
    out.push(kind);
    out.extend_from_slice(&conn_id.to_be_bytes());
    push_len_bytes(out, payload);
}

fn decode_connect_proof<P: RelayPeerId>(bytes: &[u8]) -> Result<RelayFrame<P>, RelayWireError> {
    let (peer_bytes, rest) = decode_len_bytes(bytes)?;
    let peer = P::try_from(peer_bytes).map_err(|_| RelayWireError::InvalidPeer)?;
    let (nonce, rest) = decode_exact::<RELAY_NONCE_BYTES>(rest)?;
    let (signature, rest) = decode_exact::<RELAY_SIGNATURE_BYTES>(rest)?;
    exact(rest)?;
    Ok(RelayFrame::ConnectProof {
        peer,
        nonce,
        signature,
    })
}

fn decode_connect_accept<P>(bytes: &[u8]) -> Result<RelayFrame<P>, RelayWireError> {
    let (conn_id, rest) = decode_u32(bytes)?;
    let (observed, rest) = decode_endpoint(rest)?;
    exact(rest)?;
    Ok(RelayFrame::ConnectAccept { conn_id, observed })
}

fn decode_connect_reject<P>(bytes: &[u8]) -> Result<RelayFrame<P>, RelayWireError> {
    let Some((reason, rest)) = bytes.split_first() else {
        return Err(RelayWireError::Malformed);
    };
    exact(rest)?;
    let reason = match *reason {
        1 => ConnectRejectReason::InvalidProof,
        2 => ConnectRejectReason::NoCapacity,
        _ => return Err(RelayWireError::Malformed),
    };
    Ok(RelayFrame::ConnectReject { reason })
}

fn decode_discovery<P: RelayPeerId>(bytes: &[u8]) -> Result<RelayFrame<P>, RelayWireError> {
    let (target, rest) = decode_peer(bytes)?;
    let Some((tag, rest)) = rest.split_first() else {
        return Err(RelayWireError::Malformed);
    };
    let result = match *tag {
        FOUND => {
            let (conn_id, rest) = decode_u32(rest)?;
            exact(rest)?;
            DiscoveryResult::Found { conn_id }
        }
        NOT_FOUND => {
            exact(rest)?;
            DiscoveryResult::NotFound
        }
        _ => return Err(RelayWireError::Malformed),
    };
    Ok(RelayFrame::Discovery { target, result })
}
