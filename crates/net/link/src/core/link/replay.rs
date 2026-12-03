//! The `DATA` replay window: 2,048 counters, as WireGuard's (16-link-handshake.md, rule 21).

/// Counters the window remembers below the highest one seen (rule 21).
const WINDOW: u64 = 2_048;
/// `WINDOW - 1`: a counter's bit is `counter & MASK`.
const MASK: u64 = 2_047;
/// `WINDOW` bits in 64-bit words.
const WORDS: usize = 32;

/// Which counters of one session were seen.
#[derive(Debug)]
pub(super) struct Replay {
    /// The highest counter seen, plus one; 0 before the first.
    next: u64,
    /// Bit `c mod WINDOW` is set when counter `c` was seen.
    bits: [u64; WORDS],
}

impl Default for Replay {
    fn default() -> Self {
        Self {
            next: 0,
            bits: [0; WORDS],
        }
    }
}

impl Replay {
    /// Whether `counter` is new and inside the window.
    pub(super) fn fresh(&self, counter: u64) -> bool {
        if counter >= self.next {
            return counter < u64::MAX;
        }
        match self.next.checked_sub(counter) {
            Some(back) if back <= WINDOW => !self.seen(counter),
            _ => false,
        }
    }

    /// Records `counter`, which [`Replay::fresh`] accepted.
    pub(super) fn mark(&mut self, counter: u64) {
        if counter >= self.next {
            let gap = counter.saturating_sub(self.next);
            if gap >= WINDOW {
                self.bits = [0; WORDS];
            } else {
                let mut c = self.next;
                while c < counter {
                    self.set(c, false);
                    c = c.saturating_add(1);
                }
            }
            self.next = counter.saturating_add(1);
        }
        self.set(counter, true);
    }

    fn slot(counter: u64) -> (usize, u64) {
        let bit = counter & MASK;
        let word = usize::try_from(bit >> 6).unwrap_or(0);
        (
            word,
            1_u64.wrapping_shl(u32::try_from(bit & 63).unwrap_or(0)),
        )
    }

    fn seen(&self, counter: u64) -> bool {
        let (word, mask) = Self::slot(counter);
        self.bits.get(word).is_some_and(|w| w & mask != 0)
    }

    fn set(&mut self, counter: u64, on: bool) {
        let (word, mask) = Self::slot(counter);
        if let Some(w) = self.bits.get_mut(word) {
            if on {
                *w |= mask;
            } else {
                *w &= !mask;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rule 21: each counter once, any order inside the window, nothing below it.
    #[test]
    fn the_window_takes_each_counter_once() {
        let mut r = Replay::default();
        for c in [5, 3, 4, 0, 2_052, 2_051] {
            assert!(r.fresh(c), "case={c}");
            r.mark(c);
            assert!(!r.fresh(c), "case={c} again");
        }
        assert!(!r.fresh(3), "below the window");
        assert!(r.fresh(2_050), "inside the window");
        assert!(!r.fresh(u64::MAX), "the last counter is never used");
        r.mark(10_000);
        assert!(
            r.fresh(9_999) && !r.fresh(2_052),
            "a jump clears the window"
        );
    }
}
