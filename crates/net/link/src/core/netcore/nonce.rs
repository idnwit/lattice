//! Nonces of `REGISTER`s: the OS CSPRNG in production, a seed in tests (10-netcore.md ›
//! State; .rules/verification.md, rule 2).

/// Where `REGISTER` nonces come from.
pub enum Nonces {
    /// A CSPRNG seeded from OS entropy. `None`: the OS has no randomness.
    Os(fn() -> Option<[u8; 16]>),
    /// `blake3::keyed_hash(seed, counter)`: the same seed, the same nonces.
    Seeded {
        /// The blake3 key.
        seed: [u8; 32],
        /// The counter of the next nonce.
        next: u64,
    },
}

impl Nonces {
    /// Seeded nonces, for tests.
    pub fn seeded(seed: [u8; 32]) -> Self {
        Self::Seeded { seed, next: 0 }
    }

    /// The next nonce.
    pub(crate) fn next(&mut self) -> Option<[u8; 16]> {
        match self {
            Self::Os(draw) => draw(),
            Self::Seeded { seed, next } => {
                let hash = blake3::keyed_hash(seed, &next.to_le_bytes());
                *next = next.wrapping_add(1);
                let (nonce, _) = hash.as_bytes().split_first_chunk::<16>()?;
                Some(*nonce)
            }
        }
    }
}
