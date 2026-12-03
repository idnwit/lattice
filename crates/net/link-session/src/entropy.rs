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
pub struct Draw(Stream);

#[derive(Clone)]
enum Stream {
    Os(fn(&mut [u8]) -> bool),
    Seeded { key: [u8; 32], next: u64 },
}

impl Draw {
    /// The stream of `entropy`.
    pub fn new(entropy: Entropy) -> Self {
        Self(match entropy {
            Entropy::Os(fill) => Stream::Os(fill),
            Entropy::Seeded(key) => Stream::Seeded { key, next: 0 },
        })
    }

    /// Fills `out`; false when the OS has no randomness.
    pub(crate) fn fill(&mut self, out: &mut [u8]) -> bool {
        match &mut self.0 {
            Stream::Os(fill) => fill(out),
            Stream::Seeded { key, next } => {
                let mut hasher = blake3::Hasher::new_keyed(key);
                hasher.update(&next.to_le_bytes());
                hasher.finalize_xof().fill(out);
                *next = next.wrapping_add(1);
                true
            }
        }
    }

    /// `N` random bytes; `None` when the OS has no randomness.
    pub fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut out = [0; N];
        self.fill(&mut out).then_some(out)
    }

    /// The stream for one handshake: the OS itself, or a key drawn from this seed.
    pub fn fork(&mut self) -> Option<Self> {
        match self.0 {
            Stream::Os(fill) => Some(Self(Stream::Os(fill))),
            Stream::Seeded { .. } => Some(Self(Stream::Seeded {
                key: self.bytes()?,
                next: 0,
            })),
        }
    }
}
