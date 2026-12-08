# lattice-proc-state

`latticed-proc`'s journals and process table, each journal in one fixed shared-memory region that survives `execve` (D60).

## Responsibilities

- Lay out one region per journal: header, meta, [`PROC_SLOTS`] process records, and a ring
  of 64 KiB chunks that holds the entries.
- Append, read and trim entries by absolute offset, with `Gap` below the kept range
  (`docs/architecture/04-worker.md` › Journal).
- Keep the region in memory that a new image maps again after `execve` ([`Shm`]), or on the
  heap for tests ([`Heap`]).

Not responsible for:

- PTYs, children, sockets and fan-out: `latticed-proc` owns them.
- The upgrade itself (`--check-layout`, `execve`, `--resume`): `latticed-proc` drives it with
  [`ProcState::resume`] and [`Shm::open`].
- Compression: chunks carry a `codec` byte, and phase 1 writes only `0` (raw).

## Design

Owner spec: `docs/architecture/14-proc-state.md` (D60).

| Module | Role |
|---|---|
| `core` | Sans-IO layout over `&[u8]` / `&mut [u8]`: header, meta, process table, chunks, offsets, `Gap`, trim. No I/O, no fd |
| `storage` | [`Storage`]: a fixed-size byte region |
| `storage::shm` | [`Shm`]: `memfd_create` (Linux) or `shm_open` + `shm_unlink` (macOS), mapped `MAP_SHARED`. The crate's only `unsafe` item: `mmap`, `munmap` and the slice over the mapping |
| `storage::heap` | [`Heap`]: a `Vec<u8>`, for tests |

[`ProcState`] joins a core and a storage. Every mutable field lives in the region, so
[`ProcState::resume`] over the same bytes gives the same journal and table.

- Entries are one stream of `kind u8, proc u64, len u32, bytes`. An entry may span chunks.
  Offsets count raw bytes: `Out` its length, `Exit` [`EXIT_SIZE`].
- A region with budget `b` is at most `b` bytes: the fixed part (header, meta, process table)
  rounded up to 16 KiB, then `N = floor((b - fixed) / 64 KiB)` chunks. `N < 2` fails
  (`proc.budget`), so the minimum is the fixed part + 128 KiB. When the ring is full, the
  oldest chunk drops; every entry that starts in the newest `N - 1` chunks stays (internal).
- An `Out` longer than `N - 1` chunks keeps only its last bytes, at their stream offset.

## Usage

```rust
use lattice_proc_state::{Entry, Heap, ProcState, Read};

let mut state = ProcState::<Heap>::create(b"iid", b"meta", 1 << 20)?;
state.append(&Entry::Out { proc: 1, bytes: b"hi".to_vec() });
assert_eq!(state.range(), (0, 2));
let Read::Entry { off, next, .. } = state.read(0) else { panic!("one entry") };
assert_eq!((off, next), (0, 2));
assert_eq!(state.read(2), Read::Empty);
# Ok::<(), lattice_proc_state::Error>(())
```

## Errors

[`Error::code`] gives a stable code: `proc.budget` (a budget too small for the region or
above [`MAX_BUDGET`], a bad id or meta), `proc.slots` (every process slot taken), `proc.layout` (a region that fails
the resume check), `proc.io`.

## Invariants

- `start_off ≤ end_off`; offsets only grow, also across trim.
- A read below `start_off` returns `Gap{new_start: start_off}`; reads at or above it return
  the same entries as the heap journal they replace (proptest `region_matches_the_heap_journal`).
- The region is at most `budget` bytes, and so are the kept entries; the oldest drop first.
- Internal: every entry that starts in the newest `N - 1` chunks and was not trimmed is kept.
- Any region reached by create and appends, trims and process changes resumes to the same
  state (proptest `a_region_resumes_from_its_bytes`).
- [`LAYOUT_VERSION`] changes only with a migration in the new binary.
