//! The relay probe of the dial rule (01-transport.md, Relay rule 29; specs/core/01-connectivity.md,
//! rule 19a): is a contact's `host:port` a relay? Sans-IO.
//!
//! A probe is a `REGISTER` with all-zero `node_id`, `sig` and `cookie`. It names no node. A
//! relay answers it with a `COOKIE` before it reads either field (Relay rules 17–18); a QUIC
//! endpoint drops it by its first byte.

use crate::codec::{MsgKind, RelayMsg, decode, put};

/// Appends a probe with `nonce` and the wall clock `ts` (UNIX seconds) to `out`.
pub fn encode_probe(nonce: [u8; 16], ts: u64, out: &mut Vec<u8>) {
    let parts: [&[u8]; 5] = [&[0; 32], &nonce, &ts.to_be_bytes(), &[0; 64], &[0; 16]];
    put(MsgKind::Register, &parts, out);
}

/// True when `bytes` is a `COOKIE` echoing one of `nonces`: the address is a relay. A relay
/// has no id to report (D65).
pub fn is_probe_answer(bytes: &[u8], nonces: &[[u8; 16]]) -> bool {
    matches!(decode(bytes), Ok(RelayMsg::Cookie { nonce, .. }) if nonces.contains(&nonce))
}

#[cfg(test)]
mod tests;
