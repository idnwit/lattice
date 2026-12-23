//! Shared wiring-test mocks for the `lattice-link-hybrid` integration tests.

use lattice_relay_proto::{RELAY_NONCE_BYTES, RELAY_SIGNATURE_BYTES, VerifyDecision};

/// Wiring mock, not authentication: accepts every proof without checking it.
///
/// It performs no signature check at all, so any bytes pass; it exists only
/// so wiring tests can exercise the relay pump without a key pair. The relay
/// crate's blanket impl makes it a `RelayVerifier` for any peer type when
/// passed by name. Real ed25519 composition is proven at the engine level in
/// `lattice-link-crypto`'s relay-proof tests.
pub(crate) fn accept_all_proofs<P>(
    _peer: &P,
    _nonce: &[u8; RELAY_NONCE_BYTES],
    _signature: &[u8; RELAY_SIGNATURE_BYTES],
) -> VerifyDecision {
    VerifyDecision::Accept
}

/// Test-only nonce MAC: one constant nonce, no secrecy.
pub(crate) fn fixed_mac(_data: &[u8]) -> [u8; RELAY_NONCE_BYTES] {
    [9; RELAY_NONCE_BYTES]
}
