//! Relay frames for tests (15-link.md › Harness): reads `SEND` and `RECV`, so test code
//! names no relay protocol crate.

use lattice_relay_proto::{RelayMsg, decode};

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
