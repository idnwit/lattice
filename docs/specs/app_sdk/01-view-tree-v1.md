# View tree vocabulary v1

Status: draft
Owns: widget vocabulary v1, monospace cell model, `Lines`, `Terminal`, and host-view envelope schemas, host rendering and input semantics, v1 bounds, and v1 reconciliation rules.

Abstract: this child of [01-view-tree.md](01-view-tree.md) appends `Lines`, `Terminal`, and `HostView` to the view-tree vocabulary and fixes the terminal cell model used by both view rendering and `GridScreen`. Vocabulary v0 bytes, variant indices, and frozen v0 packages remain unchanged and valid. Serialization, validation gates, and diff mechanics follow [01-view-tree-encoding.md](01-view-tree-encoding.md).

## Version and variant order

- VT-33: Vocabulary v1 appends variants to the existing enums per VT-10, and existing v0 variant indices never change.
- VT-34: A v0 tree contains only v0 widget and tone variants, and a v1 tree may contain both v0 and v1 variants.
- VT-35: A v1 host accepts vocabulary versions `0` and `1`, and an unknown tag inside an accepted version remains malformed.
- VT-36: The `Widget` enum appends variants in this exact order — `5 = lines`, `6 = terminal`, `7 = host_view`.
- VT-37: Records and variants encode fields in the order shown, with enum tags before variant fields.

```text
Widget v1 appends:
5 = lines { lines: seq<Line> }
6 = terminal { cols: u32, rows: u32, lines: seq<Line>, cursor: TerminalCursor, font_size: u32 }
7 = host_view { view: HostView }
Line { runs: seq<Run> }
Run { text: string, tone: Tone, bg: option<Tone>, attrs: u8 }
TerminalCursor { row: u32, col: u32, visible: bool, shape: CursorShape, blink: bool }
CursorShape = 0 = default | 1 = block | 2 = underline | 3 = bar
HostView { kind: string, payload: bytes }
```

- VT-38: Enum `Tone` appends `2 = term`, `3 = dim`, `4 = accent`, `5 = base`, `6 = ansi(u8)`, `7 = rgb { r: u8, g: u8, b: u8 }`.

| Tone | Token role |
|---|---|
| `default` | `fg` |
| `muted` | `fg/muted` |
| `term` | `fg/term` |
| `dim` | `fg/dim` |
| `accent` | `accent` |
| `base` | `bg/0` |
| `ansi(index)` | `ansi[index]` of `tokens.json`, index `0`–`15` |
| `rgb` | Data-derived terminal color only, never a product color |

- VT-39: `ansi` indexes above `15` are invalid, and `Rgb` never expresses a product UI color per VT-13.
- VT-40: `Run.attrs` bits are normative: bit 0 `bold`, bit 1 `dim`, bit 2 `italic`, bit 3 `underline`.
- VT-41: Bits 4–7 of `Run.attrs` are reserved and must be zero, and `inverse` is resolved into `tone` and `bg` by the viewer.
- VT-42: Run text is nonempty, bounded by `MAX_RUN_TEXT_BYTES`, and carries valid cells of the monospace cell model.
- VT-43: Adjacent runs with identical `tone`, `bg`, and `attrs` are invalid, and a blank line has an empty `runs` list.

## Monospace cell model

- VT-44: Cell segmentation follows extended grapheme clusters of Unicode Standard Annex #29, Unicode 15.1.
- VT-45: A cell holds one extended grapheme cluster, bounded by `MAX_CELL_BYTES` UTF-8 bytes, and control characters are invalid.
- VT-46: Zero-width code points, including combining marks, format controls, joiners, and variation selectors, attach to the preceding cluster in the same row.
- VT-47: An isolated zero-width scalar with no preceding cluster is discarded and occupies no cell.
- VT-48: A cluster is width 2 when it contains a scalar of East Asian Width `W` or `F` or has default emoji presentation under UTS #51, otherwise width 1.
- VT-49: A width-2 cluster occupies a leading cell and an implicit continuation cell, and run text encodes the cluster once.
- VT-50: The host renders a width-2 glyph across both cells without emitting a separate continuation glyph.
- VT-51: Run text is the concatenation of cell clusters, and its grid width is the sum of cluster widths.

## Widget validation and bounds

Validation adds these checks for each v1 widget after generic structural checks.

| Widget | Checks |
|---|---|
| `lines` | `lines.len() <= MAX_LINES`; every line obeys run rules |
| `terminal` | `1 <= cols <= MAX_TERMINAL_COLS`; `1 <= rows <= MAX_TERMINAL_ROWS`; `lines.len() == rows`; every line width at most `cols`; `cursor.row < rows`; `cursor.col < cols`; `8 <= font_size <= 32` |
| `host_view` | `kind` matches `[a-z][a-z0-9_]*` and is at most `MAX_HOST_VIEW_KIND_BYTES`; `payload.len() <= MAX_HOST_VIEW_PAYLOAD_BYTES` |

- VT-52: Every tree still obeys `MAX_TREE_BYTES`, `MAX_TREE_NODES`, `MAX_TREE_DEPTH`, and key bounds of [01-view-tree-encoding.md](01-view-tree-encoding.md).
- VT-53: The worst-case `terminal` widget fits `MAX_TREE_BYTES` of [01-view-tree-encoding.md](01-view-tree-encoding.md).
- VT-54: `MAX_LINES` and terminal bounds are fixed by the constants table below.

## Host rendering semantics

1. `lines` renders monospace rows top to bottom, fills available space, clips overflow, and emits no input events.
2. `terminal` renders a fixed `cols × rows` cell grid using `font_size` points and the bundled monospace font.
3. The host owns cell box measurement, fractional-cell rounding, and available-cell computation for `terminal`.
4. `terminal` draws run tones, backgrounds, and attributes, wide glyphs across two cells, and the cursor in `accent`.
5. A visible cursor uses `shape` and follows the terminal cursor rules; `blink` is carried and v1 renders a steady cursor, honoring the no-motion terminal rule.
6. `host_view` routes its payload to the registered host-view kind handler, and payload bytes never enter WASM.
7. An unknown host-view kind or payload failing its kind schema renders a recoverable error state, never a crash, and emits no input.
8. Host-internal state of a host view is ephemeral and dies with the element, per VT-18.

- VT-62: `terminal` draws the box-drawing characters U+2500–U+257F and block elements U+2580–U+259F as cell geometry instead of font glyphs, so strokes and fills meet the cell edges and join across adjacent cells without gaps.
- VT-63: Shade characters U+2591, U+2592, and U+2593 fill the whole cell with the run tone at 25%, 50%, and 75% opacity.
- VT-95: `lines` and `terminal` draw each cluster from the leading edge of its cell and clip it to its cells.
- VT-96: Glyphs of different cells never join into a ligature.
- VT-101: An underline spans its cells from edge to edge, so the underlines of neighbour cells meet.

## Input targeting, focus, and resize

1. Input events name a node key and target only the rendered, focus-eligible node that accepts that event kind.
2. `terminal` accepts `Key`, `Paste`, `Mouse`, and `Resize`; `lines` accepts no input events.
3. A `host_view` accepts only input event kinds defined by its host-view kind contract.
4. Host focus belongs to the focused placement; key, paste, and mouse events reach a `terminal` only while its placement is focused and input-active.
5. A focus change to a placement containing `terminal` emits a `Resize` for its measured cells before later input at that geometry.
6. The host emits `Resize` on first layout and layout change from the focused placement, coalesced per [02-input-events-v1.md](02-input-events-v1.md).
7. Event kinds are never valid for `Button`, `Input`, or `lines` outside their declared pairs, and a mismatched event is refused or dropped per host input rules.

## Reconciliation additions

1. Same key, variant, and parent with changed properties updates `lines` and `terminal` in place.
2. A `host_view` `kind` change recreates the subtree at that key, and a `payload` change updates in place without recreation.
3. A `payload` change may reset host-internal state such as media position or preview zoom per VT-17.
4. Stable keys preserve `terminal` focus and host-view state where meaningful per VT-8 and VT-17.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_TERMINAL_COLS` | largest terminal widget column count | 256 |
| `MAX_TERMINAL_ROWS` | largest terminal widget row count | 96 |
| `MAX_CELL_BYTES` | largest UTF-8 bytes of one cell cluster | 32 |
| `MAX_LINES` | most lines in one `lines` widget | 4,096 |
| `MAX_RUN_TEXT_BYTES` | largest run text in bytes | 8,192 |
| `MAX_HOST_VIEW_KIND_BYTES` | largest host-view kind string in bytes | 64 |
| `MAX_HOST_VIEW_PAYLOAD_BYTES` | largest host-view payload in bytes | 65,536 |

## Open questions

- None in version 1.
