//! Test keys, as `lattice-link`'s harness makes them.

use lattice_key::{NodeKey, SecretKeyBytes};

/// The key of `seed`.
pub(crate) fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}
