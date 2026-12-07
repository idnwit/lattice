# Terminal `GridScreen`

Status: draft
Owns: the `GridScreen` domain sync type: screen schema, patch operations, delta bounds, and publication behavior.

Abstract: `GridScreen` is the terminal app's domain type of [../core/04-sync-protocol.md](../core/04-sync-protocol.md). Its state is the visible rectangular screen, and its patch transforms one published screen exactly into the next. Scroll operations make terminal scrolling cost proportional to newly revealed content, not to the whole grid.

Wire type name: `dev.lattice.terminal.grid_screen/1`.

## State model

| Field | Meaning |
|---|---|
| `size` | `{cols, rows}` in terminal cells |
| `rows` | Exactly `rows` row entries, top to bottom |
| `cursor` | `{row, col, visible, shape, blink}`; shape is `default`, `block`, `underline`, or `bar` |

1. The logical screen is a rectangular grid of exactly `cols × rows` cells.
2. A cell carries text, foreground color, background color, and text attributes.
3. Canonical row encoding is styled runs from left to right, each `{text, fg, bg, attrs}`.
4. A row encoding ends after the last nonblank or nondefault-styled cell.
5. A wide text cell is encoded once; its continuation cell is omitted.
6. Colors are `default`, palette-indexed, or true-color RGB.
7. v1 attributes are `bold`, `dim`, `italic`, `underline`, and `inverse`.
8. A blank default cell is a space on default colors with no attributes.
9. Cursor coordinates identify a visible position inside the grid; pending-wrap state remains emulator-internal.
10. Main/alternate screen ownership is emulator metadata, not visible `GridScreen` state.
11. All positions, lengths, and widths are grid-cell units, never byte or Unicode-scalar units.
12. Empty runs are omitted.
13. Adjacent runs with identical style merge.
14. A snapshot is the canonical encoding of `size`, `rows`, and `cursor`.

## `GridPatch` operations

A domain patch is an ordered `GridPatch` list. Ops apply in order against the screen produced by earlier ops.

| Op | Meaning |
|---|---|
| `write(row, col, len, runs)` | Overwrite exactly `len` cells in one row, with wide-glyph cleanup at the edges |
| `erase(row, col, len)` | Reset `len` cells in one row to blank default cells |
| `scroll_up(top, bottom, n)` | Move rows in the inclusive region up by `n`; fill the bottom with blanks |
| `scroll_down(top, bottom, n)` | Move rows in the inclusive region down by `n`; fill the top with blanks |
| `clear()` | Reset every cell to a blank default cell |
| `set_cursor(cursor)` | Replace cursor state |
| `replace(snapshot)` | Replace size, rows, and cursor atomically |

1. Coordinates are zero-based cell positions.
2. `len` and `n` are positive; zero-length ops are malformed.
3. `write` and `erase` never wrap across a row boundary.
4. Scroll ops copy rows as if through a temporary grid.
5. Rows outside a scroll region remain unchanged.
6. `n` greater than the region height blanks the whole region.
7. `replace` is the only op of its patch when present.
8. Geometry changes only through `replace`.
9. `runs` in a write op cover exactly `len` cells.
10. Trailing blank cells inside a write span are significant and not omitted.
11. If a write or erase touches either half of a wide glyph, the untouched half becomes blank default.
12. Cell mutation ops never change cursor state.
13. A patch applies atomically; one invalid op voids the whole patch.
14. An out-of-range coordinate, overflowing span, invalid region, or malformed run is corruption → desync.

## Delta generation

The owner feeds PTY output into its private emulator immediately. At publication time it compares the last published screen with the current visible screen. It emits one `GridPatch` batch for that difference.

1. Every patch transforms the previously published screen into the current visible screen exactly.
2. Correctness never depends on PTY byte chunk boundaries.
3. Unpublished intermediate screens receive no sequence number and may be discarded.
4. A patch must never be larger than the equivalent `replace`; otherwise the owner emits `replace`.
5. Use a scroll op for an exact vertical shift when smaller than row writes.
6. Coalesce adjacent changed cells into write or erase spans when smaller.
7. Patch minimization below those bounds is a quality optimization, never a correctness requirement.
8. A well-formed bulk-scroll patch costs O(newly revealed cells + cursor), not O(`rows × cols`) per scrolled line.

## Publication and scroll speed

The terminal screen is latest-value state, not an event stream; intermediate frames have no independent replay value.

| Condition | Publication behavior |
|---|---|
| Interactive echo or cursor movement | Publish promptly so input feels local except for network latency |
| Continuous bulk output | Coalesce output and publish newer screen states instead of every intermediate state |
| Synchronized update open (`ESC[?2026h`) | Hold publication until the matching close (`ESC[?2026l`) |
| Replica too far behind for journal resume | Send the current screen snapshot rather than replaying stale frames |

1. A publication point drains all immediately available PTY output before diffing.
2. Publication batching must not delay ordinary echo beyond the interactive budget.
3. Bulk publication rate adapts downward when sync or deck application cannot keep up.
4. Synchronized-update batching is mandatory even when PTY output splits inside the update.
5. Exact latency, rate, and hold-time values are implementation constants, not wire constants.
6. A synchronized-update hold expires after `MAX_SYNC_UPDATE_HOLD`.
7. Expiry publishes the current screen and ends the hold.

## Bounds and invariants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_GRID_COLS` | largest supported grid width | code const |
| `MAX_GRID_ROWS` | largest supported grid height | code const |
| `MAX_SYNC_UPDATE_HOLD` | longest publication hold for one synchronized update | code const |

- INV-GS-1: `rows.len() == size.rows` after every snapshot or patch.
- INV-GS-2: The worst-case canonical screen encoding at maximum dimensions fits the sync snapshot bound.
- INV-GS-3: Applying the same snapshot and patch sequence yields the same screen on owner and replica.

## Open questions

- TBD: how are grapheme clusters and zero-width cells represented in the canonical cell model?
- TBD: are concealed and strikeout text attributes in the v1 cell model?
