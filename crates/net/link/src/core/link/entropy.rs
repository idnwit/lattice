//! The link's randomness: the OS in production, a seed in tests, so ephemerals, indexes and
//! cookie secrets are deterministic in the harness (15-link.md › Crypto crate;
//! .rules/verification.md, rule 2).

/// Where `LinkCore` draws its randomness from.
#[derive(Debug, Clone, Copy)]
pub enum Entropy {
    /// Fills the buffer from the OS CSPRNG; false when the OS has no randomness.
    Os(fn(&mut [u8]) -> bool),
    /// A BLAKE3 key: the same seed, the same draws.
    Seeded([u8; 32]),
}

/// One stream of draws: the core's own, or one handshake's (`snow`'s `Random`).
#[derive(Clone)]
pub(super) enum Draw {
    Os(fn(&mut [u8]) -> bool),
    Seeded { key: [u8; 32], next: u64 },
}

impl Draw {
    pub(super) fn new(entropy: Entropy) -> Self {
        match entropy {
            Entropy::Os(fill) => Self::Os(fill),
            Entropy::Seeded(key) => Self::Seeded { key, next: 0 },
        }
    }

    /// Fills `out`; false when the OS has no randomness.
    pub(super) fn fill(&mut self, out: &mut [u8]) -> bool {
        match self {
            Self::Os(fill) => fill(out),
            Self::Seeded { key, next } => {
                let mut hasher = blake3::Hasher::new_keyed(key);
                hasher.update(&next.to_le_bytes());
                hasher.finalize_xof().fill(out);
                *next = next.wrapping_add(1);
                true
            }
        }
    }

    /// `N` random bytes; `None` when the OS has no randomness.
    pub(super) fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut out = [0; N];
        self.fill(&mut out).then_some(out)
    }

    /// The stream for one handshake: the OS itself, or a key drawn from this seed.
    pub(super) fn fork(&mut self) -> Option<Self> {
        match self {
            Self::Os(fill) => Some(Self::Os(*fill)),
            Self::Seeded { .. } => Some(Self::Seeded {
                key: self.bytes()?,
                next: 0,
            }),
        }
    }
}
