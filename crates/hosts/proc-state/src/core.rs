//! Sans-IO region layout: header, meta, process table and chunks over `&[u8]` / `&mut [u8]`.
//!
//! Owner spec: `docs/architecture/14-proc-state.md` › Region layout. This module never does
//! I/O and never sees an fd. Integers are little-endian.

#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod journal;
mod procs;

pub(crate) use journal::{append, read, trim};
pub use procs::Proc;
pub(crate) use procs::{add_proc, procs, update_proc};

use crate::Error;

/// Region magic.
pub(crate) const MAGIC: [u8; 8] = *b"LATPROC\0";
/// Layout version this build reads and writes (14-proc-state.md, rule 14).
pub const LAYOUT_VERSION: u16 = 1;
/// One chunk slot, chunk header included.
pub(crate) const CHUNK: usize = 64 << 10;
/// Process slots per journal, exited ones included until `Drop`.
pub const PROC_SLOTS: u16 = 64;
/// Largest budget a region accepts.
pub const MAX_BUDGET: u64 = 256 << 20;
/// Longest meta a region holds (`lattice_proc_ipc::MAX_META_LEN`).
pub(crate) const MAX_META: usize = 64 << 10;
/// Longest journal id (`lattice_proc_ipc::JournalId::MAX_LEN`).
pub(crate) const MAX_ID: usize = 64;
/// Journal size of an `Exit` entry (04-worker.md › Journal sizing).
pub const EXIT_SIZE: u64 = 8;

/// Header field positions.
mod h {
    pub(super) const MAGIC: usize = 0;
    pub(super) const VERSION: usize = 8;
    pub(super) const PROC_SLOTS: usize = 10;
    pub(super) const CHUNK: usize = 12;
    pub(super) const CHUNKS: usize = 16;
    pub(super) const META_LEN: usize = 20;
    pub(super) const BUDGET: usize = 24;
    pub(super) const START_OFF: usize = 32;
    pub(super) const START_POS: usize = 40;
    pub(super) const END_OFF: usize = 48;
    pub(super) const WRITE_POS: usize = 56;
    pub(super) const LO_SEQ: usize = 64;
    pub(super) const ID_LEN: usize = 72;
    pub(super) const ID: usize = 80;
    pub(super) const LEN: usize = 144;
}

/// Bytes of one process record.
pub(crate) const PROC_REC: usize = 32;
/// Bytes of a chunk header: `seq, first_off, first_pos, raw_len, stored_len, codec`.
pub(crate) const CHUNK_HEAD: usize = 32;
/// The fixed part of a region is rounded up to this: the largest page size (Apple
/// silicon), so a mapping is exactly the region.
pub(crate) const PAGE: usize = 16 << 10;
/// Smallest chunk: a header plus room for the largest `Exit` encoding and more.
pub(crate) const MIN_CHUNK: usize = 64;

/// How an exited process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Exited with a code.
    Code(i32),
    /// Killed by a signal.
    Signal(i32),
}

/// One journal entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// Output of a process; its journal size is its byte count.
    Out {
        /// Process id.
        proc: u64,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// A process exited; its journal size is [`EXIT_SIZE`].
    Exit {
        /// Process id.
        proc: u64,
        /// How it ended.
        status: Status,
    },
}

/// Result of reading from an offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// The first entry at or after the requested offset.
    Entry {
        /// Offset of this entry.
        off: u64,
        /// The entry.
        entry: Entry,
        /// Offset of the next entry.
        next: u64,
        /// Stream position of the next entry: the hint for reading `next`
        /// ([`crate::ProcState::read_at`]).
        next_pos: u64,
    },
    /// The offset was dropped or trimmed; resume at `new_start`.
    Gap {
        /// Oldest offset still kept.
        new_start: u64,
    },
    /// Nothing at or after the offset yet.
    Empty,
}

/// Fixed geometry of one region, derived from its header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) chunk: usize,
    pub(crate) chunks: u64,
    pub(crate) meta_len: usize,
    pub(crate) procs_at: usize,
    pub(crate) chunks_at: usize,
    pub(crate) len: usize,
}

impl Layout {
    /// The geometry for `meta_len` bytes of meta within `budget` bytes, with `chunk`-byte
    /// chunks: the whole region fits the budget (14-proc-state.md, rule 4). The fixed part
    /// (header, meta, process table) is rounded up to [`PAGE`], so the region is whole pages
    /// on both OSes; the rest holds `N = floor(rest / chunk)` chunks. `None` when `N < 2`.
    pub(crate) fn new(meta_len: usize, budget: u64, chunk: usize) -> Option<Self> {
        if chunk < MIN_CHUNK || meta_len > MAX_META || budget > MAX_BUDGET {
            return None;
        }
        let procs_at = h::LEN.checked_add(meta_len.next_multiple_of(8))?;
        let fixed = procs_at.checked_add(usize::from(PROC_SLOTS).checked_mul(PROC_REC)?)?;
        let chunks_at = fixed.next_multiple_of(PAGE);
        let rest = usize::try_from(budget).ok()?.checked_sub(chunks_at)?;
        let chunks = rest.checked_div(chunk)?;
        let len = chunks_at.checked_add(chunks.checked_mul(chunk)?)?;
        let chunks = u64::try_from(chunks).ok().filter(|n| *n >= 2)?;
        Some(Self {
            chunk,
            chunks,
            meta_len,
            procs_at,
            chunks_at,
            len,
        })
    }

    /// Data bytes per chunk.
    pub(crate) fn data(&self) -> u64 {
        u64::try_from(self.chunk.saturating_sub(CHUNK_HEAD)).unwrap_or(0)
    }

    /// Byte position of the chunk slot that holds `seq`.
    pub(crate) fn chunk_at(&self, seq: u64) -> usize {
        let slot = usize::try_from(seq.checked_rem(self.chunks).unwrap_or(0)).unwrap_or(0);
        self.chunks_at
            .saturating_add(slot.saturating_mul(self.chunk))
    }
}

/// Writes a fresh header and meta into `buf`, which is `lay.len` zero bytes.
pub(crate) fn init(buf: &mut [u8], lay: &Layout, id: &[u8], meta: &[u8], budget: u64) {
    put(buf, h::MAGIC, &MAGIC);
    put(buf, h::VERSION, &LAYOUT_VERSION.to_le_bytes());
    put(buf, h::PROC_SLOTS, &PROC_SLOTS.to_le_bytes());
    put(buf, h::CHUNK, &u32_of(lay.chunk).to_le_bytes());
    put(
        buf,
        h::CHUNKS,
        &u32::try_from(lay.chunks).unwrap_or(0).to_le_bytes(),
    );
    put(buf, h::META_LEN, &u32_of(lay.meta_len).to_le_bytes());
    put(buf, h::BUDGET, &budget.to_le_bytes());
    put(buf, h::ID_LEN, &[u8::try_from(id.len()).unwrap_or(0)]);
    put(buf, h::ID, id);
    put(buf, h::LEN, meta);
}

/// Checks the header of a region read back after `execve`; returns its geometry.
///
/// # Errors
///
/// [`Error::Layout`] when the magic, the layout version, a size or a position is wrong.
pub(crate) fn check(buf: &[u8]) -> Result<Layout, Error> {
    if get::<8>(buf, h::MAGIC) != MAGIC {
        return Err(Error::Layout("magic"));
    }
    if u16_at(buf, h::VERSION) != LAYOUT_VERSION {
        return Err(Error::Layout("layout version"));
    }
    if u16_at(buf, h::PROC_SLOTS) != PROC_SLOTS || !(1..=MAX_ID).contains(&id_len(buf)) {
        return Err(Error::Layout("header"));
    }
    let chunk = usize::try_from(u32_at(buf, h::CHUNK)).unwrap_or(0);
    let meta_len = usize::try_from(u32_at(buf, h::META_LEN)).unwrap_or(usize::MAX);
    let lay = Layout::new(meta_len, budget(buf), chunk).ok_or(Error::Layout("sizes"))?;
    // macOS rounds a `shm_open` object up to whole pages: the region may be longer.
    if lay.len > buf.len() || u64::from(u32_at(buf, h::CHUNKS)) != lay.chunks {
        return Err(Error::Layout("length"));
    }
    journal::check(buf, &lay)?;
    Ok(lay)
}

/// The journal id.
pub(crate) fn id(buf: &[u8]) -> &[u8] {
    buf.get(h::ID..h::ID.saturating_add(id_len(buf)))
        .unwrap_or_default()
}

/// The opaque meta.
pub(crate) fn meta<'a>(buf: &'a [u8], lay: &Layout) -> &'a [u8] {
    buf.get(h::LEN..h::LEN.saturating_add(lay.meta_len))
        .unwrap_or_default()
}

/// The budget set at create.
pub(crate) fn budget(buf: &[u8]) -> u64 {
    u64_at(buf, h::BUDGET)
}

fn id_len(buf: &[u8]) -> usize {
    let [n] = get::<1>(buf, h::ID_LEN);
    usize::from(n)
}

fn u32_of(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// `N` bytes at `at`, zeros when out of range.
pub(crate) fn get<const N: usize>(buf: &[u8], at: usize) -> [u8; N] {
    buf.get(at..at.saturating_add(N))
        .and_then(|s| <[u8; N]>::try_from(s).ok())
        .unwrap_or([0; N])
}

/// Copies `v` to `at`; out of range writes nothing.
pub(crate) fn put(buf: &mut [u8], at: usize, v: &[u8]) {
    if let Some(dst) = buf.get_mut(at..at.saturating_add(v.len())) {
        dst.copy_from_slice(v);
    }
}

pub(crate) fn u16_at(buf: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(get(buf, at))
}

pub(crate) fn u32_at(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(get(buf, at))
}

pub(crate) fn u64_at(buf: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(get(buf, at))
}

pub(crate) fn i32_at(buf: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(get(buf, at))
}

/// Mutable journal positions, kept in the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cursor {
    /// Oldest offset kept, and the stream position of its entry.
    pub(crate) start_off: u64,
    pub(crate) start_pos: u64,
    /// Offset after the newest entry, and the stream position after it.
    pub(crate) end_off: u64,
    pub(crate) write_pos: u64,
    /// Oldest chunk kept.
    pub(crate) lo_seq: u64,
}

impl Cursor {
    pub(crate) fn load(buf: &[u8]) -> Self {
        Self {
            start_off: u64_at(buf, h::START_OFF),
            start_pos: u64_at(buf, h::START_POS),
            end_off: u64_at(buf, h::END_OFF),
            write_pos: u64_at(buf, h::WRITE_POS),
            lo_seq: u64_at(buf, h::LO_SEQ),
        }
    }

    pub(crate) fn store(&self, buf: &mut [u8]) {
        put(buf, h::START_OFF, &self.start_off.to_le_bytes());
        put(buf, h::START_POS, &self.start_pos.to_le_bytes());
        put(buf, h::END_OFF, &self.end_off.to_le_bytes());
        put(buf, h::WRITE_POS, &self.write_pos.to_le_bytes());
        put(buf, h::LO_SEQ, &self.lo_seq.to_le_bytes());
    }
}
