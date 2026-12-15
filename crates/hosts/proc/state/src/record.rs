use lattice_proc_ipc::{EntryKind, Offset, ProcRef, Seq, Size};
use serde::{Deserialize, Serialize};

use crate::error::StateError;
use crate::journal::PROC_OUTPUT_CHUNK_MAX_BYTES;

#[derive(Serialize)]
struct RecordRef<'a> {
    seq: u64,
    proc: ProcRef,
    event: &'a EntryKind,
}

#[derive(Serialize, Deserialize)]
struct RecordWire {
    seq: u64,
    proc: ProcRef,
    event: EntryKind,
}

/// One retained journal record returned by reads and appends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetainedRecord {
    offset: Offset,
    seq: Seq,
    proc_ref: ProcRef,
    kind: EntryKind,
    encoded: Vec<u8>,
}

impl RetainedRecord {
    pub(crate) fn new(
        offset: Offset,
        seq: Seq,
        proc_ref: ProcRef,
        kind: EntryKind,
        encoded: Vec<u8>,
    ) -> Self {
        Self {
            offset,
            seq,
            proc_ref,
            kind,
            encoded,
        }
    }

    /// Record start offset in the journal stream (PR-52).
    pub fn offset(&self) -> Offset {
        self.offset
    }

    /// Contiguous journal sequence number (PR-52).
    pub fn seq(&self) -> Seq {
        self.seq
    }

    /// Source process reference `{ proc, epoch }` (PR-52).
    pub fn proc_ref(&self) -> ProcRef {
        self.proc_ref
    }

    /// Decoded event payload.
    pub fn kind(&self) -> &EntryKind {
        &self.kind
    }

    /// Stored canonical postcard bytes of `{ seq, proc, event }`.
    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }
}

/// Canonical postcard bytes of `{ seq, proc, event }` (PR-52).
pub(crate) fn encode_record(
    seq: Seq,
    proc_ref: ProcRef,
    event: &EntryKind,
) -> Result<Vec<u8>, StateError> {
    let wire = RecordRef {
        seq: seq.raw(),
        proc: proc_ref,
        event,
    };
    postcard::to_allocvec(&wire).map_err(|_| StateError::Corrupt)
}

/// Strictly decodes canonical record bytes and validates the PR-52 value.
pub(crate) fn decode_record(encoded: &[u8]) -> Result<(Seq, ProcRef, EntryKind), StateError> {
    let wire: RecordWire = postcard::from_bytes(encoded).map_err(|_| StateError::Corrupt)?;
    validate_wire(&wire)?;
    let canonical = encode_record(Seq::new(wire.seq), wire.proc, &wire.event)?;
    if canonical != encoded {
        return Err(StateError::Corrupt);
    }
    Ok((Seq::new(wire.seq), wire.proc, wire.event))
}

fn validate_wire(wire: &RecordWire) -> Result<(), StateError> {
    if wire.proc.proc().raw() == 0 || wire.proc.epoch().raw() == 0 {
        return Err(StateError::Corrupt);
    }
    match &wire.event {
        EntryKind::Output { bytes } => {
            if bytes.is_empty() || bytes.len() > PROC_OUTPUT_CHUNK_MAX_BYTES {
                return Err(StateError::Corrupt);
            }
        }
        EntryKind::Exit { .. } => {}
        EntryKind::Resize { size } => {
            if Size::try_new(size.cols(), size.rows()).is_err() {
                return Err(StateError::Corrupt);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_proc_ipc::{Epoch, ExitStatus, ProcId};

    fn proc_ref() -> ProcRef {
        ProcRef::new(ProcId::try_new(1).unwrap(), Epoch::try_new(2).unwrap())
    }

    #[test]
    fn record_bytes_match_pr_52_field_and_variant_order() {
        let out = EntryKind::Output {
            bytes: b"hi".to_vec(),
        };
        let bytes = encode_record(Seq::new(1), proc_ref(), &out).unwrap();
        assert_eq!(bytes, vec![1, 1, 2, 0, 2, b'h', b'i']);
        let exit = EntryKind::Exit {
            status: ExitStatus::Code(3),
        };
        let bytes = encode_record(Seq::new(2), proc_ref(), &exit).unwrap();
        assert_eq!(bytes, vec![2, 1, 2, 1, 0, 6]);
        let resize = EntryKind::Resize {
            size: Size::try_new(80, 24).unwrap(),
        };
        let bytes = encode_record(Seq::new(3), proc_ref(), &resize).unwrap();
        assert_eq!(bytes, vec![3, 1, 2, 2, 80, 24]);
    }

    #[test]
    fn decode_rejects_noncanonical_trailing_and_invalid_values() {
        let out = EntryKind::Output {
            bytes: b"x".to_vec(),
        };
        let mut trailing = encode_record(Seq::new(0), proc_ref(), &out).unwrap();
        trailing.push(0);
        assert_eq!(decode_record(&trailing), Err(StateError::Corrupt));

        let zero_proc = [0u8, 0, 0, 0, 1, b'x'];
        assert_eq!(decode_record(&zero_proc), Err(StateError::Corrupt));

        let empty = RecordWire {
            seq: 0,
            proc: proc_ref(),
            event: EntryKind::Output { bytes: Vec::new() },
        };
        let bytes = postcard::to_allocvec(&empty).unwrap();
        assert_eq!(decode_record(&bytes), Err(StateError::Corrupt));

        let valid = RecordWire {
            seq: 0,
            proc: proc_ref(),
            event: EntryKind::Output {
                bytes: b"ok".to_vec(),
            },
        };
        let bytes = postcard::to_allocvec(&valid).unwrap();
        let (seq, proc_ref_back, kind) = decode_record(&bytes).unwrap();
        assert_eq!(
            (seq.raw(), proc_ref_back, kind),
            (0, proc_ref(), valid.event)
        );
    }
}
