//! Journal entries in a ring of chunks (14-proc-state.md, rules 4–8).
//!
//! The entries form one stream of encoded bytes: `kind u8, proc u64, len u32, bytes`.
//! Stream position `pos` lives in chunk `pos / data`, in slot `seq % N`. Offsets count raw
//! entry bytes (04-worker.md › Journal); `Exit` counts [`EXIT_SIZE`].

use super::{
    CHUNK_HEAD, Cursor, EXIT_SIZE, Entry, Layout, Read, Status, get, i32_at, put, u32_at, u64_at,
};
use crate::Error;

/// Encoded entry header: `kind u8, proc u64, len u32`.
const HDR: u64 = 13;
/// `first_off` of a chunk in which no entry starts.
const NONE: u64 = u64::MAX;
const KIND_OUT: u8 = 1;
const KIND_EXIT: u8 = 2;
/// Codec of a raw chunk; `1` (lz4) is reserved for phase 2 (rule 7).
const CODEC_RAW: u8 = 0;

/// Chunk header field positions.
mod c {
    pub(super) const SEQ: usize = 0;
    pub(super) const FIRST_OFF: usize = 8;
    pub(super) const FIRST_POS: usize = 16;
    pub(super) const RAW_LEN: usize = 20;
    pub(super) const STORED_LEN: usize = 24;
    pub(super) const CODEC: usize = 28;
}

impl Layout {
    fn seq_of(&self, pos: u64) -> u64 {
        pos.checked_div(self.data()).unwrap_or(0)
    }

    fn within(&self, pos: u64) -> u64 {
        pos.checked_rem(self.data()).unwrap_or(0)
    }

    /// Largest payload an entry keeps: an entry spans at most `N - 1` chunks of data.
    fn max_payload(&self) -> u64 {
        let ring = self.data().saturating_mul(self.chunks.saturating_sub(1));
        ring.saturating_sub(HDR)
    }

    /// Byte position of stream position `pos` inside the region.
    fn byte_at(&self, pos: u64) -> usize {
        let within = usize::try_from(self.within(pos)).unwrap_or(0);
        self.chunk_at(self.seq_of(pos))
            .saturating_add(CHUNK_HEAD)
            .saturating_add(within)
    }
}

/// The newest chunk written, if any.
fn last_seq(lay: &Layout, c: &Cursor) -> Option<u64> {
    c.write_pos.checked_sub(1).map(|p| lay.seq_of(p))
}

/// Appends an entry, dropping the oldest chunks while the ring is full (rule 6).
///
/// An empty `Out` is ignored. An `Out` longer than `N - 1` chunks keeps only its last bytes,
/// at the offset those bytes had in the stream.
pub(crate) fn append(buf: &mut [u8], lay: &Layout, entry: &Entry) {
    let exit = match entry {
        Entry::Exit { status, .. } => status_bytes(*status),
        Entry::Out { .. } => [0; 5],
    };
    let (kind, proc, payload): (u8, u64, &[u8]) = match entry {
        Entry::Out { proc, bytes } => (KIND_OUT, *proc, bytes),
        Entry::Exit { proc, .. } => (KIND_EXIT, *proc, &exit),
    };
    if payload.is_empty() {
        return;
    }
    let skip = len64(payload).saturating_sub(lay.max_payload());
    let payload = payload
        .get(usize::try_from(skip).unwrap_or(usize::MAX)..)
        .unwrap_or_default();
    let raw = if kind == KIND_OUT {
        len64(payload)
    } else {
        EXIT_SIZE
    };
    let mut c = super::Cursor::load(buf);
    let was_empty = c.start_pos == c.write_pos;
    let off = c.end_off.saturating_add(skip);
    let pos = c.write_pos;
    let enc = HDR.saturating_add(len64(payload));
    let last = lay.seq_of(pos.saturating_add(enc).saturating_sub(1));
    c.lo_seq = c
        .lo_seq
        .max(last.saturating_add(1).saturating_sub(lay.chunks));
    let mut head = [kind; 13];
    put(&mut head, 1, &proc.to_le_bytes());
    put(
        &mut head,
        9,
        &u32::try_from(payload.len()).unwrap_or(0).to_le_bytes(),
    );
    write_stream(buf, lay, pos, &head);
    write_stream(buf, lay, pos.saturating_add(HDR), payload);
    mark_first(buf, lay, pos, off);
    c.write_pos = pos.saturating_add(enc);
    c.end_off = off.saturating_add(raw);
    // An empty journal starts at the new entry; a cut `Out` drops every older entry, as
    // its head did (04-worker.md › Journal sizing).
    if was_empty || skip > 0 {
        (c.start_off, c.start_pos) = (off, pos);
        c.lo_seq = c.lo_seq.max(lay.seq_of(pos));
    }
    if c.start_pos < c.lo_seq.saturating_mul(lay.data()) {
        (c.start_off, c.start_pos) = first_entry(buf, lay, &c, c.lo_seq);
    }
    c.store(buf);
}

/// Reads the first entry at or after `from`. `hint` is the `next_pos` an earlier read
/// returned with `from` as its `next`: an entry boundary, so no search is needed.
pub(crate) fn read(buf: &[u8], lay: &Layout, from: u64, hint: Option<u64>) -> Read {
    let c = Cursor::load(buf);
    if from < c.start_off {
        return Read::Gap {
            new_start: c.start_off,
        };
    }
    let (off, pos) = match hint {
        // Positions below `start_pos` may be overwritten; at or above it they never change.
        Some(pos) if pos >= c.start_pos && from < c.end_off => (from, pos),
        _ => locate(buf, lay, &c, from),
    };
    if pos >= c.write_pos {
        return Read::Empty;
    }
    decode(buf, lay, pos).map_or(Read::Empty, |(entry, raw, len)| Read::Entry {
        off,
        entry,
        next: off.saturating_add(raw),
        next_pos: pos.saturating_add(HDR).saturating_add(len),
    })
}

/// Drops every entry that starts before `upto` and frees the chunks wholly before the
/// first kept entry. Returns the new `start_off`.
pub(crate) fn trim(buf: &mut [u8], lay: &Layout, upto: u64) -> u64 {
    let mut c = Cursor::load(buf);
    let upto = upto.min(c.end_off);
    if upto <= c.start_off {
        return c.start_off;
    }
    (c.start_off, c.start_pos) = locate(buf, lay, &c, upto);
    c.lo_seq = c.lo_seq.max(lay.seq_of(c.start_pos));
    c.store(buf);
    c.start_off
}

/// Checks the journal positions and chunk headers of a region read back after `execve`.
pub(super) fn check(buf: &[u8], lay: &Layout) -> Result<(), Error> {
    let c = Cursor::load(buf);
    let ring = lay.data().saturating_mul(lay.chunks);
    let ok = c.start_off <= c.end_off
        && c.start_pos <= c.write_pos
        && lay.seq_of(c.start_pos) >= c.lo_seq
        && c.write_pos
            .saturating_sub(c.lo_seq.saturating_mul(lay.data()))
            <= ring
        && (c.start_pos == c.write_pos) == (c.start_off == c.end_off);
    if !ok {
        return Err(Error::Layout("journal positions"));
    }
    let Some(last) = last_seq(lay, &c) else {
        return Ok(());
    };
    for seq in c.lo_seq..=last {
        let at = lay.chunk_at(seq);
        if u64_at(buf, at.saturating_add(c::SEQ)) != seq {
            return Err(Error::Layout("chunk seq"));
        }
        if get::<1>(buf, at.saturating_add(c::CODEC)) != [CODEC_RAW] {
            return Err(Error::Layout("chunk codec"));
        }
    }
    Ok(())
}

/// Offset and position of the first entry with offset ≥ `from`, or the end.
fn locate(buf: &[u8], lay: &Layout, c: &Cursor, from: u64) -> (u64, u64) {
    if from >= c.end_off {
        return (c.end_off, c.write_pos);
    }
    let lo = lay.seq_of(c.start_pos);
    let (mut a, mut b) = (lo, last_seq(lay, c).unwrap_or(lo).saturating_add(1));
    let mut best = None;
    while a < b {
        let mid = a.saturating_add(b.saturating_sub(a) / 2);
        match chunk_key(buf, lay, lo, mid) {
            Some((off, _)) if off > from => b = mid,
            key => {
                best = key.or(best);
                a = mid.saturating_add(1);
            }
        }
    }
    let (mut off, mut pos) = match best {
        Some((off, pos)) if pos >= c.start_pos => (off, pos),
        _ => (c.start_off, c.start_pos),
    };
    while off < from && pos < c.write_pos {
        let (kind, _, len) = head(buf, lay, pos);
        pos = pos.saturating_add(HDR).saturating_add(len);
        off = off.saturating_add(raw_size(kind, len));
    }
    (off, pos)
}

/// The first entry that starts in the newest chunk at or below `seq` (down to `lo`) that
/// has one. Keys only grow with `seq`.
fn chunk_key(buf: &[u8], lay: &Layout, lo: u64, seq: u64) -> Option<(u64, u64)> {
    (lo..=seq).rev().find_map(|s| first_in(buf, lay, s))
}

/// The first entry that starts in chunk `seq`: its offset and stream position.
fn first_in(buf: &[u8], lay: &Layout, seq: u64) -> Option<(u64, u64)> {
    let at = lay.chunk_at(seq);
    let off = u64_at(buf, at.saturating_add(c::FIRST_OFF));
    let within = u64::from(u32_at(buf, at.saturating_add(c::FIRST_POS)));
    let pos = seq.saturating_mul(lay.data()).saturating_add(within);
    (off != NONE).then_some((off, pos))
}

/// The first entry in chunks `from_seq..`, else the end.
fn first_entry(buf: &[u8], lay: &Layout, c: &Cursor, from_seq: u64) -> (u64, u64) {
    let Some(last) = last_seq(lay, c) else {
        return (c.end_off, c.write_pos);
    };
    (from_seq..=last)
        .find_map(|s| first_in(buf, lay, s))
        .unwrap_or((c.end_off, c.write_pos))
}

/// Records the entry at `pos` as its chunk's first entry, unless one starts there already.
fn mark_first(buf: &mut [u8], lay: &Layout, pos: u64, off: u64) {
    let at = lay.chunk_at(lay.seq_of(pos));
    if u64_at(buf, at.saturating_add(c::FIRST_OFF)) == NONE {
        put(buf, at.saturating_add(c::FIRST_OFF), &off.to_le_bytes());
        let within = u32::try_from(lay.within(pos)).unwrap_or(0);
        put(buf, at.saturating_add(c::FIRST_POS), &within.to_le_bytes());
    }
}

/// Copies `bytes` to stream position `pos`, starting each new chunk with a fresh header.
fn write_stream(buf: &mut [u8], lay: &Layout, mut pos: u64, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let (seq, within) = (lay.seq_of(pos), lay.within(pos));
        let at = lay.chunk_at(seq);
        if within == 0 {
            put(buf, at.saturating_add(c::SEQ), &seq.to_le_bytes());
            put(buf, at.saturating_add(c::FIRST_OFF), &NONE.to_le_bytes());
            put(buf, at.saturating_add(c::FIRST_POS), &[0; 4]);
            put(buf, at.saturating_add(c::CODEC), &[CODEC_RAW]);
        }
        let room = lay.data().saturating_sub(within);
        let n = usize::try_from(room).unwrap_or(usize::MAX).min(bytes.len());
        let Some((now, rest)) = bytes.split_at_checked(n) else {
            return;
        };
        put(buf, lay.byte_at(pos), now);
        let used = u32::try_from(within.saturating_add(len64(now))).unwrap_or(0);
        put(buf, at.saturating_add(c::RAW_LEN), &used.to_le_bytes());
        put(buf, at.saturating_add(c::STORED_LEN), &used.to_le_bytes());
        (pos, bytes) = (pos.saturating_add(len64(now)), rest);
    }
}

/// Copies stream bytes from `pos` into `out`.
fn read_stream(buf: &[u8], lay: &Layout, mut pos: u64, mut out: &mut [u8]) {
    while !out.is_empty() {
        let room = lay.data().saturating_sub(lay.within(pos));
        let n = usize::try_from(room).unwrap_or(usize::MAX).min(out.len());
        let at = lay.byte_at(pos);
        let (now, rest) = std::mem::take(&mut out).split_at_mut(n);
        match buf.get(at..at.saturating_add(n)) {
            Some(src) => now.copy_from_slice(src),
            None => now.fill(0),
        }
        (pos, out) = (pos.saturating_add(len64(now)), rest);
    }
}

/// The entry header at `pos`: kind, proc, payload length.
fn head(buf: &[u8], lay: &Layout, pos: u64) -> (u8, u64, u64) {
    let mut h = [0; 13];
    read_stream(buf, lay, pos, &mut h);
    let [kind, ..] = h;
    (kind, u64_at(&h, 1), u64::from(u32_at(&h, 9)))
}

/// The entry at `pos`, its journal size and payload length. `None` on a corrupt entry.
fn decode(buf: &[u8], lay: &Layout, pos: u64) -> Option<(Entry, u64, u64)> {
    let (kind, proc, len) = head(buf, lay, pos);
    if len > lay.max_payload() {
        return None;
    }
    let mut payload = vec![0; usize::try_from(len).ok()?];
    read_stream(buf, lay, pos.saturating_add(HDR), &mut payload);
    let entry = match kind {
        KIND_OUT => Entry::Out {
            proc,
            bytes: payload,
        },
        KIND_EXIT => Entry::Exit {
            proc,
            status: parse_status(&payload)?,
        },
        _ => return None,
    };
    Some((entry, raw_size(kind, len), len))
}

/// Journal size of an entry: `Out` its byte count, `Exit` [`EXIT_SIZE`].
fn raw_size(kind: u8, len: u64) -> u64 {
    if kind == KIND_EXIT { EXIT_SIZE } else { len }
}

fn status_bytes(status: Status) -> [u8; 5] {
    let (k, v) = match status {
        Status::Code(v) => (0, v),
        Status::Signal(v) => (1, v),
    };
    let mut b = [k; 5];
    put(&mut b, 1, &v.to_le_bytes());
    b
}

fn parse_status(b: &[u8]) -> Option<Status> {
    match get::<1>(b, 0) {
        [0] if b.len() == 5 => Some(Status::Code(i32_at(b, 1))),
        [1] if b.len() == 5 => Some(Status::Signal(i32_at(b, 1))),
        _ => None,
    }
}

fn len64(b: &[u8]) -> u64 {
    u64::try_from(b.len()).unwrap_or(u64::MAX)
}
