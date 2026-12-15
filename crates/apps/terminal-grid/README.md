# lattice-terminal-grid

Pure `GridScreen` domain type of the terminal app: canonical snapshot and
patch codecs, validation, atomic patch apply, delta generation, and the
`DomainType` registration of `dev.lattice.terminal.grid_screen` version 1.
Implements `docs/specs/apps/01-terminal-gridscreen.md` and
`docs/specs/apps/01-terminal-gridscreen-encoding.md`. The crate owns no
emulator, PTY, I/O, clock, publication timer, or sync engine.

## Quick start

```rust
use lattice_terminal_grid::{
    Color, Cursor, CursorShape, Row, Run, Size, Snapshot, apply_patch,
    apply_patch_bytes, decode_snapshot, diff_snapshots, encode_patch,
    encode_snapshot,
};

let size = Size::try_new(4, 1).expect("valid size");
let run = Run::try_new("hi", Color::Default, Color::Default, 0).expect("valid run");
let row = Row::try_new(vec![run]).expect("canonical row");
let old = Snapshot::try_new(
    size,
    vec![row],
    Cursor::new(0, 0, true, CursorShape::Block, false),
)
.expect("valid snapshot");
assert_eq!(decode_snapshot(&encode_snapshot(&old)).expect("canonical"), old);

let next_row = Row::try_new(vec![
    Run::try_new("bye", Color::Palette(2), Color::Default, 0).expect("valid run"),
])
.expect("canonical row");
let new = Snapshot::try_new(
    size,
    vec![next_row],
    Cursor::new(0, 3, true, CursorShape::Bar, false),
)
.expect("valid snapshot");
let patch = diff_snapshots(&old, &new).expect("screen changed");
assert_eq!(apply_patch(&old, &patch).expect("valid patch"), new);
let bytes = apply_patch_bytes(&encode_snapshot(&old), &encode_patch(&patch))
    .expect("canonical patch applies");
assert_eq!(bytes, encode_snapshot(&new));
```

Register the domain type in the terminal stream family's registry:

```rust
use lattice_sync_state::DomainType;
use lattice_terminal_grid::{
    GRID_SCREEN_TYPE_NAME, GRID_SCREEN_VERSION, grid_screen_domain, grid_screen_registry,
};

let domain = grid_screen_domain();
assert_eq!(domain.type_name(), GRID_SCREEN_TYPE_NAME);
assert_eq!(domain.version(), GRID_SCREEN_VERSION);
let registry = grid_screen_registry();
drop(registry);
```

## Interface

- [`Snapshot`] is the validated canonical screen `{ size, rows, cursor }`.
  [`Size`] rejects zero or out-of-range dimensions, [`Row`] enforces
  canonical run merge and trailing-blank omission, [`Run`] validates cell
  text and reserved attribute bits, and [`Snapshot::try_new`] checks row
  count (INV-GS-1), row widths, cursor bounds, and `MAX_GRID_SNAPSHOT_BYTES`.
- [`encode_snapshot`] and [`decode_snapshot`] are the canonical postcard
  snapshot boundary. Decode is strict: malformed, trailing, non-minimal
  varint, unknown enum tag, invalid UTF-8/bool, reserved attrs, and any
  validation failure reject the payload.
- [`GridPatch`] is a 1–`MAX_GRID_PATCH_OPS` op list. [`GridOp`] variant
  tags are `0 = write`, `1 = erase`, `2 = scroll_up`, `3 = scroll_down`,
  `4 = clear`, `5 = set_cursor`, `6 = replace`; payload types [`WriteOp`],
  [`EraseOp`], and [`ScrollOp`] encode fields in spec order. `replace` is
  the sole op when present.
- [`encode_patch`] and [`decode_patch`] are the canonical postcard patch
  boundary. `decode_patch` validates op structure, run canonicality, write
  span coverage, `replace` exclusivity, op count, and
  `MAX_GRID_PATCH_BYTES`; state-relative ranges are checked by apply.
  Decoding bounds sequence lengths (`MAX_GRID_ROWS`, `MAX_GRID_COLS`,
  `MAX_GRID_PATCH_OPS`) and run text bytes before allocating them.
- [`apply_patch`] applies ops in order on a copy of `old` and returns the
  canonical new [`Snapshot`]. Wide glyphs split by a write or erase blank
  the untouched half, scrolls copy through a temporary grid, cell mutations
  and `clear` keep the cursor, and a sole `replace` returns its snapshot.
  Any invalid op fails the whole apply atomically. Adjacent same-style cells
  are merged only when parsing the merged run text yields the exact original
  cluster sequence and widths; re-segmenting concatenations fail with
  [`GridError::Unencodable`] instead of losing cells. [`apply_patch_bytes`]
  is the bytes-to-bytes form used by [`lattice_sync_state::DomainType`].
- [`diff_snapshots`] compares two snapshots and returns `None` when equal.
  A geometry change emits a sole `replace`. For equal sizes it compares a
  row-write patch (coalesced writes/erases, wide-glyph aligned) with exact
  vertical scroll candidates (scroll op plus writes only for revealed rows
  and changed rows outside the region). It chooses scroll only when its
  complete patch is strictly smaller than the row-write patch, and emits
  any candidate only when its canonical encoding is strictly smaller than
  the equivalent `replace`, within op and byte bounds; otherwise it emits
  `replace`.
- [`GridScreenDomain`] implements `DomainType` with
  [`GRID_SCREEN_TYPE_NAME`] `dev.lattice.terminal.grid_screen` and
  [`GRID_SCREEN_VERSION`] `1`; [`grid_screen_domain`] and
  [`grid_screen_registry`] construct it.

Constants live in [`MAX_GRID_COLS`] (256), [`MAX_GRID_ROWS`] (96),
[`MAX_GRID_SNAPSHOT_BYTES`] (1,032,512), [`MAX_GRID_PATCH_BYTES`]
(1,032,512), [`MAX_GRID_PATCH_OPS`] (1,024), [`MAX_SYNC_UPDATE_HOLD`]
(100 ms), and [`MAX_CELL_BYTES`] (32). Attribute bits are [`ATTR_BOLD`],
[`ATTR_DIM`], [`ATTR_ITALIC`], [`ATTR_UNDERLINE`], and [`ATTR_INVERSE`];
[`ATTR_RESERVED_MASK`] must be zero.

## Cell model

Cell segmentation and width reuse the public monospace cell model of
`lattice-view-tree`: [`cells`](lattice_view_tree::cells),
[`monospace_width`](lattice_view_tree::monospace_width), and the pinned
`CELL_MODEL_UNICODE_VERSION` (Unicode 15.1). Grid and view-tree therefore
agree byte-for-byte on cluster boundaries and widths (VT-44/47/48/51). The
crate has no direct Unicode dependency; the earlier local
`unicode-width` `0.1.14` and `unicode-segmentation` `1.14.0` pins were
removed when the shared model landed.

Control characters are rejected. Isolated zero-width scalars are discarded
by the shared cell model, so a canonical run never carries one and
validation rejects run text whose segmentation discards any scalar
(encoding rule 3). Zero-width scalars with a preceding base attach to that
cluster. A width-2 cluster occupies a leading cell and an implicit
continuation cell omitted from run text. Every cell cluster is at most
`MAX_CELL_BYTES` UTF-8 bytes.

## Errors and invariants

All failures are [`GridError`], each carrying a stable
[`GridError::code`] from the `grid.` namespace; all are corruption at a
sync domain boundary. The crate upholds INV-GS-1 (`rows.len() ==
size.rows`), INV-GS-2 (worst-case snapshot 1,032,394 bytes within
`MAX_GRID_SNAPSHOT_BYTES`), and INV-GS-3 (deterministic apply). Encoding is
canonical: equal screens encode to identical bytes.
