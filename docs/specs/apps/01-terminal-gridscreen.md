# Terminal `GridScreen`

Status: draft
Owns: the `GridScreen` domain sync type: screen model, patch semantics, delta generation, publication behavior, and invariants.

Abstract: `GridScreen` is the terminal app's domain type of [../core/04-sync-protocol.md](../core/04-sync-protocol.md). Its state is the visible rectangular screen, and its patch transforms one published screen exactly into the next. Scroll operations make terminal scrolling cost proportional to newly revealed content, not to the whole grid. Exact canonical snapshot and patch wire encodings live in [01-terminal-gridscreen-encoding.md](01-terminal-gridscreen-encoding.md).

Wire domain type: `dev.lattice.terminal.grid_screen`, version `1` (display name `dev.lattice.terminal.grid_screen/1`).

## State model

| Field | Meaning |
|---|---|
| `size` | `{cols, rows}` in terminal cells |
| `rows` | Exactly `rows` canonical row entries, top to bottom |
| `cursor` | `{row, col, visible, shape, blink}`; shape is `default`, `block`, `underline`, or `bar` |

1. The logical screen is a rectangular grid of exactly `cols × rows` cells.
2. A cell carries text, foreground color, background color, and text attributes.
3. A cell holds one extended grapheme cluster from the monospace cell model of [01-view-tree-v1.md](../app_sdk/01-view-tree-v1.md#monospace-cell-model).
4. Zero-width code points attach to the preceding base cluster, and an isolated zero-width scalar is discarded.
5. A width-2 cluster occupies a leading cell and an implicit continuation cell.
6. Canonical row encoding is styled runs from left to right, each `{text, fg, bg, attrs}`.
7. A row encoding ends after the last nonblank or nondefault-styled cell.
8. A wide text cell is encoded once, and its continuation cell is omitted from run text.
9. Colors are `default`, palette-indexed (`0`–`255`), or true-color RGB (`r, g, b` bytes).
10. v1 attributes are `bold`, `dim`, `italic`, `underline`, and `inverse`.
11. Concealed and strikeout attributes are excluded from v1 and reserved bits are rejected.
12. A blank default cell is a space on default colors with no attributes.
13. Cursor coordinates identify a visible position inside the grid, and pending-wrap state remains emulator-internal.
14. Main/alternate screen ownership is emulator metadata, not visible `GridScreen` state.
15. All positions, lengths, and widths are grid-cell units, never byte or Unicode-scalar units.
16. Empty runs are omitted, adjacent runs with identical style merge, and a canonical row has no empty or split runs.
17. A snapshot is the canonical encoding of `size`, `rows`, and `cursor` per the encoding child.
18. Canonical snapshots encode equal screens to identical bytes, and validation rejects noncanonical snapshots.

## `GridPatch` operations

A domain patch is an ordered `GridPatch` op list. Ops apply in order against the screen produced by earlier ops.

| Op | Meaning |
|---|---|
| `write(row, col, len, runs)` | Overwrite exactly `len` cells in one row, with wide-glyph cleanup at the edges |
| `erase(row, col, len)` | Reset `len` cells in one row to blank default cells |
| `scroll_up(top, bottom, n)` | Move rows in the inclusive region up by `n` and fill the bottom with blanks |
| `scroll_down(top, bottom, n)` | Move rows in the inclusive region down by `n` and fill the top with blanks |
| `clear()` | Reset every cell to a blank default cell |
| `set_cursor(cursor)` | Replace cursor state |
| `replace(snapshot)` | Replace size, rows, and cursor atomically |

1. Coordinates are zero-based cell positions.
2. `len` and `n` are positive, and zero-length ops are malformed.
3. `write` and `erase` never wrap across a row boundary, with `row < rows` and `col + len ≤ cols`.
4. `write` runs cover exactly `len` cells, and trailing blank cells inside the write span are significant.
5. Write runs follow canonical merge and nonempty rules, with no empty run and no adjacent equal-style split.
6. If a write or erase touches either half of a wide glyph, the untouched half becomes blank default.
7. Scroll ops copy rows as if through a temporary grid, and rows outside a scroll region remain unchanged.
8. `n` greater than or equal to the region height blanks the whole region.
9. `replace` is the only op of its patch when present, and geometry changes only through `replace`.
10. Cell mutation ops and `clear` never change cursor state.
11. A patch applies atomically, and one invalid op voids the whole patch.
12. An empty op list, out-of-range coordinate, overflowing span, invalid region, or malformed run is corruption.
13. Patch decoding, validation, and pure apply follow [01-terminal-gridscreen-encoding.md](01-terminal-gridscreen-encoding.md).
14. Any invalid domain snapshot or patch is corruption → desync per SP-41 of [../core/04-sync-state.md](../core/04-sync-state.md).

## Delta generation

The owner feeds PTY output into its private emulator immediately. At publication time it compares the last published screen with the current visible screen and emits one `GridPatch` for that difference.

1. Every emitted patch transforms the previously published screen into the current visible screen exactly.
2. A publication with no screen difference emits no delta, never an empty op list.
3. Correctness never depends on PTY byte chunk boundaries.
4. Unpublished intermediate screens receive no sequence number and may be discarded.
5. The canonical encoded patch must be strictly smaller than the equivalent `replace`; otherwise the owner emits `replace`.
6. Use a scroll op for an exact vertical shift when its complete patch is strictly smaller than the row-write patch.
7. Coalesce adjacent changed cells into canonical write or erase spans when smaller.
8. Patch minimization below those bounds is a quality optimization, never a correctness requirement.
9. The diff oracle applies the emitted patch to the old snapshot and requires exact equality with the new snapshot.
10. A well-formed bulk-scroll patch costs O(newly revealed cells + cursor), not O(`rows × cols`) per scrolled line.

## Publication and scroll speed

The terminal screen is latest-value state, not an event stream, so intermediate frames have no independent replay value.

| Condition | Publication behavior |
|---|---|
| Interactive echo or cursor movement | Publish promptly so input feels local except for network latency |
| Continuous bulk output | Coalesce output and publish newer screen states instead of every intermediate state |
| Synchronized update open (`ESC[?2026h`) | Hold publication until `ESC[?2026l` or hold expiry |
| Replica too far behind for journal resume | Send the current screen snapshot rather than replaying stale frames |

1. A publication point drains all immediately available PTY output before diffing.
2. Publication batching must not delay ordinary echo beyond the interactive budget.
3. Bulk publication rate adapts downward when sync or deck application cannot keep up.
4. Synchronized-update batching is mandatory even when PTY output splits inside the update.
5. A synchronized update is boolean: repeated open events do not extend the hold, and close ends it.
6. A synchronized-update hold expires after `MAX_SYNC_UPDATE_HOLD`, publishes the current screen, and ends the hold.
7. Exact interactive and bulk rate values are implementation constants, not wire constants.

## Bounds and invariants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_GRID_COLS` | largest supported grid width | 256 |
| `MAX_GRID_ROWS` | largest supported grid height | 96 |
| `MAX_GRID_SNAPSHOT_BYTES` | largest canonical snapshot payload | 1,032,512 |
| `MAX_GRID_PATCH_BYTES` | largest canonical patch payload | 1,032,512 |
| `MAX_GRID_PATCH_OPS` | most ops in one `GridPatch` | 1,024 |
| `MAX_SYNC_UPDATE_HOLD` | longest publication hold for one synchronized update | 100 ms |

- INV-GS-1: `rows.len() == size.rows` after every accepted snapshot and every applied patch.
- INV-GS-2: The worst-case canonical snapshot is 1,032,394 bytes, within `MAX_GRID_SNAPSHOT_BYTES` and the sync state bounds.
- INV-GS-3: Applying the same snapshot and patch sequence yields the same screen on owner and replica.

## Open questions

- TBD: which later `GridScreen` version adds concealed, strikeout, or styled underline attributes?
