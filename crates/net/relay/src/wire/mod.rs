//! The four relay datagrams: exact shapes, one type byte, payload to the end.

mod address;
#[cfg(test)]
mod tests;

use crate::types::{
    RELAY_NONCE_BYTES, RELAY_SIGNATURE_BYTES, RELAY_TAG_BYTES, RelayPeerId, WorkerTag,
};
use bytes::Bytes;
use std::net::SocketAddr;

// The type bytes avoid both connectivity control tags (0x00 to 0x03) and the
// payload bit 0x40, so one socket can tell relay datagrams from peer datagrams.
const TYPE_REGISTER: u8 = 0x30;
const TYPE_CHALLENGE: u8 = 0x31;
const TYPE_BY_WORKER: u8 = 0x32;
const TYPE_BY_CLIENT: u8 = 0x33;
/// Canonical `peer_id` length on the wire (CX-11).
const PEER_BYTES: usize = 32;

/// Whether `first` is the type byte of a relay datagram.
#[must_use]
pub const fn is_relay_datagram(first: u8) -> bool {
    matches!(first, TYPE_REGISTER..=TYPE_BY_CLIENT)
}

/// One relay datagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayFrame<P> {
    /// Worker to relay: the signed registration.
    Register {
        /// Claimed worker identity.
        peer: P,
        /// Nonce the signature covers.
        nonce: [u8; RELAY_NONCE_BYTES],
        /// Signature over the domain string and the nonce.
        signature: [u8; RELAY_SIGNATURE_BYTES],
    },
    /// Relay to worker: the current nonce and the observed address.
    Challenge {
        /// Nonce valid for the observed address.
        nonce: [u8; RELAY_NONCE_BYTES],
        /// Source address of the answered register.
        observed: SocketAddr,
    },
    /// Between a client and the relay: the worker is named by its tag.
    ByWorker {
        /// Worker tag.
        tag: WorkerTag,
        /// Opaque payload.
        payload: Bytes,
    },
    /// Between the relay and a worker: the client is named by its address.
    ByClient {
        /// Client address.
        client: SocketAddr,
        /// Opaque payload.
        payload: Bytes,
    },
}

impl<P: RelayPeerId> RelayFrame<P> {
    /// Encodes the datagram.
    #[must_use]
    pub fn encode(&self) -> Bytes {
        let mut out = Vec::new();
        match self {
            Self::Register {
                peer,
                nonce,
                signature,
            } => {
                out.push(TYPE_REGISTER);
                out.extend_from_slice(peer.as_ref());
                out.extend_from_slice(nonce);
                out.extend_from_slice(signature);
            }
            Self::Challenge { nonce, observed } => {
                out.push(TYPE_CHALLENGE);
                out.extend_from_slice(nonce);
                address::put(&mut out, *observed);
            }
            Self::ByWorker { tag, payload } => {
                out.push(TYPE_BY_WORKER);
                out.extend_from_slice(tag);
                out.extend_from_slice(payload);
            }
            Self::ByClient { client, payload } => {
                out.push(TYPE_BY_CLIENT);
                address::put(&mut out, *client);
                out.extend_from_slice(payload);
            }
        }
        Bytes::from(out)
    }

    /// Decodes one datagram.
    ///
    /// # Errors
    ///
    /// [`RelayWireError`] for an unknown type, a wrong length, or a bad field.
    pub fn decode(bytes: &[u8]) -> Result<Self, RelayWireError> {
        let (&kind, rest) = bytes.split_first().ok_or(RelayWireError::Empty)?;
        match kind {
            TYPE_REGISTER => Self::decode_register(rest),
            TYPE_CHALLENGE => Self::decode_challenge(rest),
            TYPE_BY_WORKER => {
                let (tag, payload) = take::<RELAY_TAG_BYTES>(rest)?;
                Ok(Self::ByWorker {
                    tag: *tag,
                    payload: Bytes::copy_from_slice(payload),
                })
            }
            TYPE_BY_CLIENT => {
                let (client, payload) = address::take(rest)?;
                Ok(Self::ByClient {
                    client,
                    payload: Bytes::copy_from_slice(payload),
                })
            }
            _ => Err(RelayWireError::UnknownType),
        }
    }

    fn decode_register(rest: &[u8]) -> Result<Self, RelayWireError> {
        let (peer, rest) = take::<PEER_BYTES>(rest)?;
        let (nonce, rest) = take::<RELAY_NONCE_BYTES>(rest)?;
        let (signature, rest) = take::<RELAY_SIGNATURE_BYTES>(rest)?;
        end(rest)?;
        let peer = P::try_from(peer.as_slice()).map_err(|_| RelayWireError::BadPeer)?;
        Ok(Self::Register {
            peer,
            nonce: *nonce,
            signature: *signature,
        })
    }

    fn decode_challenge(rest: &[u8]) -> Result<Self, RelayWireError> {
        let (nonce, rest) = take::<RELAY_NONCE_BYTES>(rest)?;
        let (observed, rest) = address::take(rest)?;
        end(rest)?;
        Ok(Self::Challenge {
            nonce: *nonce,
            observed,
        })
    }
}

fn take<const N: usize>(bytes: &[u8]) -> Result<(&[u8; N], &[u8]), RelayWireError> {
    bytes
        .split_first_chunk::<N>()
        .ok_or(RelayWireError::Truncated)
}

const fn end(rest: &[u8]) -> Result<(), RelayWireError> {
    if rest.is_empty() {
        Ok(())
    } else {
        Err(RelayWireError::TrailingBytes)
    }
}

/// Why a datagram is not a relay frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RelayWireError {
    /// No bytes.
    #[error("empty relay datagram")]
    Empty,
    /// Unknown type byte.
    #[error("unknown relay message type")]
    UnknownType,
    /// A field is cut off.
    #[error("truncated relay datagram")]
    Truncated,
    /// Bytes follow an exact-length message.
    #[error("trailing bytes after a relay message")]
    TrailingBytes,
    /// Unknown address family byte.
    #[error("unknown address family")]
    BadAddress,
    /// The peer bytes are not a peer identity.
    #[error("invalid peer identity")]
    BadPeer,
}

impl RelayWireError {
    /// Stable machine-readable class.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Empty => "relay.wire.empty",
            Self::UnknownType => "relay.wire.unknown_type",
            Self::Truncated => "relay.wire.truncated",
            Self::TrailingBytes => "relay.wire.trailing_bytes",
            Self::BadAddress => "relay.wire.bad_address",
            Self::BadPeer => "relay.wire.bad_peer",
        }
    }
}
