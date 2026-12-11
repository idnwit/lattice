use curve25519_dalek::montgomery::MontgomeryPoint;

/// Whether a Diffie-Hellman result is not all zero (CX-45), in constant time.
pub(crate) fn contributory(dh: &[u8; 32]) -> bool {
    use subtle::ConstantTimeEq as _;
    !bool::from(dh.ct_eq(&[0; 32]))
}

/// X25519 scalar multiplication with clamping at use time and the contributory check.
pub(crate) fn x25519(secret: &[u8; 32], public: &[u8; 32]) -> Option<[u8; 32]> {
    let shared = zeroize::Zeroizing::new(MontgomeryPoint(*public).mul_clamped(*secret).to_bytes());
    contributory(&shared).then_some(*shared)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_identity::NodeKey;

    #[test]
    fn non_contributory_dh_is_rejected() {
        let key = NodeKey::from_seed([9; 32]);
        assert_eq!(
            x25519(key.x25519_secret().as_bytes(), &[0; 32]),
            None,
            "case=zero public"
        );
    }
}
