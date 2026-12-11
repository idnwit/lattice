use crate::NoiseError;
use crate::record::{ControlRecord, MAX_RECORD_LEN};
use crate::replay::Replay;
use snow::StatelessTransportState;

/// Bytes of the cleartext counter prefix on every control frame (CX-35): the counter is
/// not secret; the AEAD tag authenticates it through the transport transcript.
const COUNTER_LEN: usize = 8;
/// Bytes of the AEAD tag.
const TAG_LEN: usize = 16;

/// Confirmed control-session keys, counters and replay state.
///
/// Sessions never reuse a counter (CX-35): `seal` fails with
/// [`NoiseError::CounterExhausted`] rather than wrapping.
#[derive(Debug)]
pub struct ControlSession {
    transport: StatelessTransportState,
    next_send: u64,
    replay: Replay,
    session_index: u32,
}

impl ControlSession {
    pub(crate) fn new(transport: StatelessTransportState, session_index: u32) -> Self {
        Self {
            transport,
            next_send: 0,
            replay: Replay::default(),
            session_index,
        }
    }

    /// The nonzero per-peer session index this session adopted: the initiator's
    /// proposal on both sides (CX-53).
    #[must_use]
    pub const fn session_index(&self) -> u32 {
        self.session_index
    }

    /// The counter the next sealed record will carry.
    #[must_use]
    pub const fn next_counter(&self) -> u64 {
        self.next_send
    }

    /// Seals `record` into one control frame: counter prefix, then ciphertext.
    ///
    /// # Errors
    ///
    /// [`NoiseError::Malformed`] when the encoded record exceeds the bounded size;
    /// [`NoiseError::CounterExhausted`] when the send counter is spent;
    /// [`NoiseError::DecryptFailed`] never, but other transport failures map to
    /// [`NoiseError::HandshakeFailed`].
    pub fn seal(&mut self, record: &ControlRecord) -> Result<Vec<u8>, NoiseError> {
        let counter = self.next_send;
        if counter == u64::MAX {
            return Err(NoiseError::CounterExhausted);
        }
        let plain = record.encode()?;
        let mut out = vec![
            0;
            COUNTER_LEN
                .saturating_add(plain.len())
                .saturating_add(TAG_LEN)
        ];
        let (head, body) = out.split_at_mut(COUNTER_LEN);
        head.copy_from_slice(&counter.to_be_bytes());
        let n = self
            .transport
            .write_message(counter, &plain, body)
            .map_err(|_| NoiseError::HandshakeFailed)?;
        out.truncate(COUNTER_LEN.saturating_add(n));
        self.next_send = counter.saturating_add(1);
        Ok(out)
    }

    /// Opens one control frame: replay check first, then authentication, then typed decode.
    ///
    /// A failed authentication marks nothing (CX-35, CX-38): the window only advances on
    /// records that decrypt.
    ///
    /// # Errors
    ///
    /// [`NoiseError::Malformed`] for truncated frames or undecodable plaintext;
    /// [`NoiseError::Replay`] for repeated or too-old counters;
    /// [`NoiseError::DecryptFailed`] for authentication failures.
    pub fn open(&mut self, frame: &[u8]) -> Result<ControlRecord, NoiseError> {
        let (counter, sealed) = frame
            .split_first_chunk::<COUNTER_LEN>()
            .ok_or(NoiseError::Malformed)?;
        let counter = u64::from_be_bytes(*counter);
        if !self.replay.fresh(counter) {
            return Err(NoiseError::Replay);
        }
        if sealed.len() > MAX_RECORD_LEN.saturating_add(TAG_LEN) {
            return Err(NoiseError::Malformed);
        }
        let mut plain = vec![0; sealed.len()];
        let n = self
            .transport
            .read_message(counter, sealed, &mut plain)
            .map_err(|_| NoiseError::DecryptFailed)?;
        self.replay.mark(counter);
        plain.truncate(n);
        ControlRecord::decode(&plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;

    #[test]
    fn sealed_records_open_in_any_order_inside_the_window() {
        let (mut a, mut b) = testkit::confirmed_pair(1, 2);
        let one = a
            .seal(&ControlRecord::Ping {
                seq: 1,
                timestamp: 11,
            })
            .unwrap();
        let two = a
            .seal(&ControlRecord::Ping {
                seq: 2,
                timestamp: 12,
            })
            .unwrap();
        assert_ne!(one, two, "case=distinct frames");
        assert_eq!(
            b.open(&two),
            Ok(ControlRecord::Ping {
                seq: 2,
                timestamp: 12
            }),
            "case=out of order"
        );
        assert_eq!(
            b.open(&one),
            Ok(ControlRecord::Ping {
                seq: 1,
                timestamp: 11
            }),
            "case=late inside window"
        );
        assert_eq!(b.open(&one), Err(NoiseError::Replay), "case=replayed");
    }

    #[test]
    fn tampered_and_truncated_frames_open_nothing() {
        let (mut a, mut b) = testkit::confirmed_pair(3, 4);
        let frame = a.seal(&ControlRecord::Confirm).unwrap();
        let mut tampered = frame.clone();
        if let Some(last) = tampered.last_mut() {
            *last ^= 1;
        }
        assert_eq!(
            b.open(&tampered),
            Err(NoiseError::DecryptFailed),
            "case=tampered"
        );
        // The failed open marks nothing: the honest frame still opens.
        assert_eq!(
            b.open(&frame),
            Ok(ControlRecord::Confirm),
            "case=honest after tamper"
        );
        assert_eq!(
            b.open(&frame[..4]),
            Err(NoiseError::Malformed),
            "case=truncated"
        );
    }

    #[test]
    fn counters_are_monotonic_and_the_prefix_is_clear() {
        let (mut a, _b) = testkit::confirmed_pair(5, 6);
        assert_eq!(a.next_counter(), 0, "case=initial");
        let frame = a.seal(&ControlRecord::Confirm).unwrap();
        let (prefix, _) = frame.split_first_chunk::<8>().unwrap();
        assert_eq!(u64::from_be_bytes(*prefix), 0, "case=first counter");
        assert_eq!(a.next_counter(), 1, "case=advanced");
    }

    #[test]
    fn exhausted_counters_never_wrap() {
        let (mut a, _b) = testkit::confirmed_pair(7, 8);
        a.next_send = u64::MAX;
        assert_eq!(
            a.seal(&ControlRecord::Confirm),
            Err(NoiseError::CounterExhausted),
            "case=exhausted"
        );
    }

    #[test]
    fn both_directions_are_independent() {
        let (mut a, mut b) = testkit::confirmed_pair(9, 10);
        let forth = a.seal(&ControlRecord::Meta(vec![1])).unwrap();
        let back = b.seal(&ControlRecord::Meta(vec![2])).unwrap();
        assert_eq!(
            b.open(&forth),
            Ok(ControlRecord::Meta(vec![1])),
            "case=a to b"
        );
        assert_eq!(
            a.open(&back),
            Ok(ControlRecord::Meta(vec![2])),
            "case=b to a"
        );
        // Cross-session frames authenticate nothing.
        let (mut c, _d) = testkit::confirmed_pair(11, 12);
        assert_eq!(
            c.open(&forth),
            Err(NoiseError::DecryptFailed),
            "case=wrong session"
        );
    }
}
