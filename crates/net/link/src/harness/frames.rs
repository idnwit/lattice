//! Relay frames for tests (15-link.md › Harness): builds and reads `SEND`, `RECV`,
//! `REGISTER` and `REG_OK`, so test code names no relay protocol crate.

use lattice_key::NodeId;
use lattice_relay_proto::{RelayMsg, decode, encode};

/// Bytes a `SEND` adds in front of its packet.
pub const SEND_HEADER: usize = lattice_relay_proto::SEND_HEADER_LEN;

/// The packet a `SEND` or `RECV` carries; any other datagram as it is.
pub fn inner(bytes: &[u8]) -> &[u8] {
    match decode(bytes) {
        Ok(RelayMsg::Send { packet, .. } | RelayMsg::Recv { packet, .. }) => packet,
        _ => bytes,
    }
}

/// Whether `bytes` is a `SEND`.
pub fn is_send(bytes: &[u8]) -> bool {
    matches!(decode(bytes), Ok(RelayMsg::Send { .. }))
}

/// Whether `bytes` is a `RECV`.
pub fn is_recv(bytes: &[u8]) -> bool {
    matches!(decode(bytes), Ok(RelayMsg::Recv { .. }))
}

/// Whether `bytes` is a `REGISTER` (a relay probe included).
pub fn is_register(bytes: &[u8]) -> bool {
    matches!(decode(bytes), Ok(RelayMsg::Register { .. }))
}

/// Whether `bytes` is a `REG_OK`.
pub fn is_reg_ok(bytes: &[u8]) -> bool {
    matches!(decode(bytes), Ok(RelayMsg::RegOk { .. }))
}

/// A `RECV` of `packet` from `src`, as a relay forwards it.
pub fn recv(src: NodeId, packet: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    encode(&RelayMsg::Recv { src, packet }, &mut out);
    out
}
