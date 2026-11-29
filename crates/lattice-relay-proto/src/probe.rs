//! The relay probe of the dial rule (01-transport.md, Relay rule 29; specs/02-connectivity.md,
//! rule 19a): is a contact's `host:port` a relay? Sans-IO.
//!
//! A probe is a `REGISTER` with all-zero `node_id`, `sig` and `cookie`. It names no node. A
//! relay answers it with a `COOKIE` before it reads either field (Relay rules 17–18); a QUIC
//! endpoint drops it by its first byte.

use lattice_key::NodeId;

use crate::codec::{MsgKind, RelayMsg, decode, put};

/// What a `COOKIE` answering a probe says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeAnswer {
    /// A relay with this id (Relay rule 24).
    Relay(NodeId),
    /// A relay that sends no id: `relay.no_id` without a pin (specs/02-connectivity.md, rule 24).
    RelayNoId,
}

/// Appends a probe with `nonce` and the wall clock `ts` (UNIX seconds) to `out`.
pub fn encode_probe(nonce: [u8; 16], ts: u64, out: &mut Vec<u8>) {
    let parts: [&[u8]; 5] = [&[0; 32], &nonce, &ts.to_be_bytes(), &[0; 64], &[0; 16]];
    put(MsgKind::Register, &parts, out);
}

/// The answer in `bytes` when it is a `COOKIE` echoing one of `nonces`; `None` otherwise.
pub fn probe_answer(bytes: &[u8], nonces: &[[u8; 16]]) -> Option<ProbeAnswer> {
    let RelayMsg::Cookie {
        nonce, relay_id, ..
    } = decode(bytes).ok()?
    else {
        return None;
    };
    if !nonces.contains(&nonce) {
        return None;
    }
    Some(relay_id.map_or(ProbeAnswer::RelayNoId, ProbeAnswer::Relay))
}

#[cfg(test)]
mod tests;
