#![doc = include_str!("../README.md")]

mod core;
mod storage;

use crate::core::{CHUNK, MAX_ID};
pub use crate::core::{
    EXIT_SIZE, Entry, LAYOUT_VERSION, MAX_BUDGET, PROC_SLOTS, Proc, Read, Status,
};
pub use storage::{Heap, Shm, Storage};

use crate::core::Layout;

/// Why a region cannot be created, resumed or changed.
#[derive(Debug)]
pub enum Error {
    /// The budget is above [`MAX_BUDGET`] or below the region's fixed part (header, meta,
    /// process table, rounded up to 16 KiB) plus two chunks, or the meta or id is too long.
    Budget,
    /// Every process slot is taken ([`PROC_SLOTS`]).
    Slots,
    /// The region's header, layout version or positions are wrong; names the check.
    Layout(&'static str),
    /// The OS refused the memory.
    Io(std::io::Error),
}

impl Error {
    /// Stable code: `proc.budget`, `proc.slots`, `proc.layout`, `proc.io`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Budget => "proc.budget",
            Self::Slots => "proc.slots",
            Self::Layout(_) => "proc.layout",
            Self::Io(_) => "proc.io",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Layout(what) => write!(f, "{}: {what}", self.code()),
            Self::Io(e) => write!(f, "{}: {}", self.code(), e.kind()),
            _ => f.write_str(self.code()),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// One journal and its process table in one fixed region.
///
/// Every mutable field lives in the region: after `execve`, [`ProcState::resume`] over the
/// same bytes gives the same journal and table.
#[derive(Debug)]
pub struct ProcState<S> {
    storage: S,
    lay: Layout,
}

impl<S: Storage> ProcState<S> {
    /// A new empty journal `id` with opaque `meta` in a region of at most `budget` bytes.
    ///
    /// # Errors
    ///
    /// [`Error::Budget`] for a budget too small for the region or above [`MAX_BUDGET`], an
    /// empty id or one longer than 64 bytes, or meta longer than 64 KiB; [`Error::Io`] when
    /// the memory cannot be created.
    pub fn create(id: &[u8], meta: &[u8], budget: u64) -> Result<Self, Error> {
        Self::create_with(id, meta, budget, CHUNK)
    }

    /// [`ProcState::create`] with `chunk`-byte chunks (tests use small ones).
    pub(crate) fn create_with(
        id: &[u8],
        meta: &[u8],
        budget: u64,
        chunk: usize,
    ) -> Result<Self, Error> {
        if id.is_empty() || id.len() > MAX_ID {
            return Err(Error::Budget);
        }
        let lay = Layout::new(meta.len(), budget, chunk).ok_or(Error::Budget)?;
        let mut storage = S::create(lay.len)?;
        core::init(storage.bytes_mut(), &lay, id, meta, budget);
        Ok(Self { storage, lay })
    }

    /// The journal in a region written by an earlier image (14-proc-state.md, rule 16).
    ///
    /// # Errors
    ///
    /// [`Error::Layout`] when the magic, [`LAYOUT_VERSION`], a size or a position is wrong.
    pub fn resume(storage: S) -> Result<Self, Error> {
        let lay = core::check(storage.bytes())?;
        Ok(Self { storage, lay })
    }

    /// The storage under the region.
    pub fn storage(&self) -> &S {
        &self.storage
    }

    /// The journal id.
    pub fn id(&self) -> &[u8] {
        core::id(self.storage.bytes())
    }

    /// The opaque meta set at create.
    pub fn meta(&self) -> &[u8] {
        core::meta(self.storage.bytes(), &self.lay)
    }

    /// The budget set at create.
    pub fn budget(&self) -> u64 {
        core::budget(self.storage.bytes())
    }

    /// Kept range `(start_off, end_off)`.
    pub fn range(&self) -> (u64, u64) {
        let c = core::Cursor::load(self.storage.bytes());
        (c.start_off, c.end_off)
    }

    /// Appends an entry; drops the oldest chunks when the ring is full.
    pub fn append(&mut self, entry: &Entry) {
        core::append(self.storage.bytes_mut(), &self.lay, entry);
    }

    /// The first entry at or after `from`, a `Gap` below `start_off`, or `Empty`.
    pub fn read(&self, from: u64) -> Read {
        core::read(self.storage.bytes(), &self.lay, from, None)
    }

    /// [`ProcState::read`] without a search: `hint` is the `next_pos` of the read whose
    /// `next` was `from`. A sequential reader passes it on; a wrong pair reads garbage.
    pub fn read_at(&self, from: u64, hint: Option<u64>) -> Read {
        core::read(self.storage.bytes(), &self.lay, from, hint)
    }

    /// Drops every entry that starts before `upto`; returns the new `start_off`.
    pub fn trim(&mut self, upto: u64) -> u64 {
        core::trim(self.storage.bytes_mut(), &self.lay, upto)
    }

    /// Adds a process record.
    ///
    /// # Errors
    ///
    /// [`Error::Slots`] when all [`PROC_SLOTS`] are taken.
    pub fn add_proc(&mut self, proc: &Proc) -> Result<(), Error> {
        core::add_proc(self.storage.bytes_mut(), &self.lay, proc)
    }

    /// Replaces the record with `proc`'s id. Returns `false` when there is none.
    pub fn update_proc(&mut self, proc: &Proc) -> bool {
        core::update_proc(self.storage.bytes_mut(), &self.lay, proc)
    }

    /// Every process record, by id.
    pub fn procs(&self) -> Vec<Proc> {
        core::procs(self.storage.bytes(), &self.lay)
    }
}

#[cfg(test)]
mod tests;
