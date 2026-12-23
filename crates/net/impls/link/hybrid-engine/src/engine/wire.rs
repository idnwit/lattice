use bytes::Bytes;
use lattice_identity::x25519_public;
use lattice_link_contract::Transmit;
use lattice_link_contract::{LinkError, MAX_DATAGRAM, NodeId};
use lattice_relay_proto::RelayTransmit;

/// Outer control type byte for a Noise initiation frame.
pub const TAG_INIT: u8 = 0x00;
/// Outer control type byte for a Noise response frame.
pub const TAG_RESP: u8 = 0x01;
/// Outer control type byte for an indexed encrypted control record.
pub const TAG_DATA: u8 = 0x02;
/// Outer control type byte echoing an unknown session index.
pub const TAG_UNKNOWN_INDEX: u8 = 0x03;
/// The fixed upper-layer payload bit in the first byte (CX-52).
pub const PAYLOAD_BIT: u8 = 0x40;
/// Largest outer connectivity control datagram, including its type byte.
pub const MAX_CONTROL_DATAGRAM: usize = MAX_DATAGRAM;

// Exact crypto wire body lengths. They are duplicated as wire constants here
// because the crypto crate owns the bodies, while this engine owns outer framing.
/// An `INIT` body without the pairing block; the tests build junk of it.
#[cfg(test)]
pub(crate) const INIT_BODY_LEN: usize = 144;
pub(crate) const RESP_BODY_LEN: usize = 48;
pub(crate) const INDEX_LEN: usize = 4;
pub(crate) fn transmit_of(action: RelayTransmit) -> Transmit {
    Transmit::new(action.to(), action.bytes().clone())
}

pub(crate) fn tagged(tag: u8, body: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(body.len() + 1);
    out.push(tag);
    out.extend_from_slice(body);
    Bytes::from(out)
}

pub(crate) fn tagged_index(tag: u8, index: u32, body: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(body.len() + 1 + INDEX_LEN);
    out.push(tag);
    out.extend_from_slice(&index.to_be_bytes());
    out.extend_from_slice(body);
    Bytes::from(out)
}

/// Validates a peer identity against CX-44 through the crypto crate.
pub(crate) fn validate_identity(peer: NodeId) -> Result<(), LinkError> {
    x25519_public(&peer).map_err(|_| LinkError::InvalidPeer)?;
    Ok(())
}
