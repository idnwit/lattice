use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::bounds::JOURNAL_ID_BYTES;
use crate::tags::tag;
use lattice_proc_wire::FrameError;

/// Journal id: 16 raw `iid` bytes, opaque to `latticed-proc` (LP-15 tag `0x03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JournalId([u8; JOURNAL_ID_BYTES]);

impl JournalId {
    /// Builds a journal id from exactly [`JOURNAL_ID_BYTES`] bytes.
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `JOURNAL` for any other length.
    pub fn try_new(bytes: &[u8]) -> Result<Self, FrameError> {
        let array = <[u8; JOURNAL_ID_BYTES]>::try_from(bytes)
            .map_err(|_| FrameError::BadValue(tag::JOURNAL))?;
        Ok(Self(array))
    }

    /// Builds a journal id from its raw array.
    pub fn from_bytes(bytes: [u8; JOURNAL_ID_BYTES]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// Process id assigned by `latticed-proc`: nonzero and unique per journal (PR-40, LP-31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ProcId(u64);

impl<'de> Deserialize<'de> for ProcId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u64::deserialize(deserializer)?;
        Self::try_new(raw).map_err(|_| D::Error::custom("proc id must be nonzero"))
    }
}

impl ProcId {
    /// Wraps a nonzero process id.
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `PROC` for zero.
    pub fn try_new(raw: u64) -> Result<Self, FrameError> {
        if raw == 0 {
            return Err(FrameError::BadValue(tag::PROC));
        }
        Ok(Self(raw))
    }

    /// The raw id.
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// Process-session epoch: nonzero and increasing per journal (PR-40, LP-31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Epoch(u64);

impl<'de> Deserialize<'de> for Epoch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u64::deserialize(deserializer)?;
        Self::try_new(raw).map_err(|_| D::Error::custom("epoch must be nonzero"))
    }
}

impl Epoch {
    /// Wraps a nonzero epoch.
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `EPOCH` for zero.
    pub fn try_new(raw: u64) -> Result<Self, FrameError> {
        if raw == 0 {
            return Err(FrameError::BadValue(tag::EPOCH));
        }
        Ok(Self(raw))
    }

    /// The raw epoch.
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// Process reference within one journal: both fields nonzero (PR-40).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ProcRef {
    proc: ProcId,
    epoch: Epoch,
}

impl ProcRef {
    /// Builds a process reference from validated parts.
    pub fn new(proc: ProcId, epoch: Epoch) -> Self {
        Self { proc, epoch }
    }

    /// Builds a process reference from raw values, rejecting zero.
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `PROC` or `EPOCH` for zero.
    pub fn try_new(proc: u64, epoch: u64) -> Result<Self, FrameError> {
        Ok(Self::new(ProcId::try_new(proc)?, Epoch::try_new(epoch)?))
    }

    /// The process id.
    pub fn proc(self) -> ProcId {
        self.proc
    }

    /// The process-session epoch.
    pub fn epoch(self) -> Epoch {
        self.epoch
    }
}

/// Absolute byte offset into a journal since `Open`; only grows across `Trim` (LP-25).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Offset(u64);

impl Offset {
    /// Wraps a raw offset.
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// The raw offset.
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// Contiguous journal record sequence number (LP-25).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(u64);

impl Seq {
    /// Wraps a raw sequence number.
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// The raw sequence number.
    pub fn raw(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_id_requires_sixteen_bytes() {
        assert_eq!(JournalId::try_new(&[1; 16]).unwrap().as_bytes(), &[1; 16]);
        assert_eq!(
            JournalId::try_new(&[1; 15]),
            Err(FrameError::BadValue(tag::JOURNAL))
        );
        assert_eq!(
            JournalId::try_new(&[1; 17]),
            Err(FrameError::BadValue(tag::JOURNAL))
        );
        assert_eq!(JournalId::from_bytes([2; 16]).as_bytes(), &[2; 16]);
    }

    #[test]
    fn process_ids_and_epochs_are_nonzero() {
        assert_eq!(ProcId::try_new(0), Err(FrameError::BadValue(tag::PROC)));
        assert_eq!(Epoch::try_new(0), Err(FrameError::BadValue(tag::EPOCH)));
        let reference = ProcRef::try_new(3, 4).unwrap();
        assert_eq!((reference.proc().raw(), reference.epoch().raw()), (3, 4));
        assert_eq!(
            ProcRef::new(ProcId::try_new(1).unwrap(), Epoch::try_new(2).unwrap()),
            ProcRef::try_new(1, 2).unwrap()
        );
        assert_eq!(ProcRef::try_new(0, 2), Err(FrameError::BadValue(tag::PROC)));
    }

    #[test]
    fn deserialization_enforces_nonzero_ids() {
        assert!(postcard::from_bytes::<ProcId>(&[0]).is_err());
        assert_eq!(postcard::from_bytes::<ProcId>(&[7]).unwrap().raw(), 7);
        assert!(postcard::from_bytes::<Epoch>(&[0]).is_err());
        assert_eq!(postcard::from_bytes::<Epoch>(&[7]).unwrap().raw(), 7);
        assert!(postcard::from_bytes::<ProcRef>(&[0, 1]).is_err());
        assert!(postcard::from_bytes::<ProcRef>(&[1, 0]).is_err());
        assert_eq!(
            postcard::from_bytes::<ProcRef>(&[1, 2]).unwrap(),
            ProcRef::try_new(1, 2).unwrap()
        );
    }

    #[test]
    fn journal_ids_order_byte_wise() {
        let mut ids = [
            JournalId::from_bytes([2; 16]),
            JournalId::from_bytes([1; 16]),
            JournalId::from_bytes([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]),
        ];
        ids.sort();
        assert_eq!(ids[0].as_bytes()[0], 0);
        assert_eq!(ids[1].as_bytes()[0], 1);
        assert_eq!(ids[2].as_bytes()[0], 2);
    }
}
