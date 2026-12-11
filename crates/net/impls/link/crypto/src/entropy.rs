use blake2::Blake2s256;
use blake2::digest::Digest;

/// Where handshake randomness is drawn from.
#[derive(Debug, Clone, Copy)]
pub enum Entropy {
    /// Fills the buffer from the OS CSPRNG; false when the OS has no randomness.
    Os(fn(&mut [u8]) -> bool),
    /// A deterministic stream for tests: the same seed, the same draws.
    Seeded([u8; 32]),
}

/// One stream of draws: one handshake's (`snow`'s `Random`).
#[derive(Clone)]
pub(crate) struct Draw(Stream);

#[derive(Clone)]
enum Stream {
    Os(fn(&mut [u8]) -> bool),
    Seeded { key: [u8; 32], next: u64 },
}

impl Draw {
    /// The stream of `entropy`.
    pub(crate) fn new(entropy: Entropy) -> Self {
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
                // Test-only deterministic stream: BLAKE2s-256 of key and counter, one block
                // per 32 bytes. Not a production primitive; production draws are `Os`.
                for chunk in out.chunks_mut(32) {
                    let mut hash = Blake2s256::new();
                    Digest::update(&mut hash, *key);
                    Digest::update(&mut hash, next.to_le_bytes());
                    let block: [u8; 32] = hash.finalize().into();
                    let (head, _) = block.split_at(chunk.len());
                    chunk.copy_from_slice(head);
                    *next = next.wrapping_add(1);
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_streams_are_deterministic_and_distinct() {
        let (mut a, mut b) = (
            Draw::new(Entropy::Seeded([1; 32])),
            Draw::new(Entropy::Seeded([1; 32])),
        );
        let (mut x, mut y) = ([0u8; 64], [0u8; 64]);
        assert!(a.fill(&mut x) && b.fill(&mut y), "case=fill");
        assert_eq!(x, y, "case=same seed");
        assert_ne!(x, [0; 64], "case=not zero");
        let mut c = Draw::new(Entropy::Seeded([2; 32]));
        let mut z = [0u8; 64];
        assert!(c.fill(&mut z), "case=fill c");
        assert_ne!(x, z, "case=other seed");
    }

    #[test]
    fn os_draws_use_the_injected_fill() {
        fn fill(out: &mut [u8]) -> bool {
            out.fill(7);
            true
        }
        let mut draw = Draw::new(Entropy::Os(fill));
        let mut out = [0u8; 32];
        assert!(draw.fill(&mut out), "case=ok");
        assert_eq!(out, [7; 32], "case=injected");
        assert!(
            !Draw::new(Entropy::Os(|_| false)).fill(&mut out),
            "case=failure"
        );
    }
}
