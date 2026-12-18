# Terminal `GridScreen` encoding

Status: draft
Owns: exact canonical snapshot and `GridPatch` wire encodings, validation, pure apply, byte bounds, and domain-type registration of `GridScreen`.

Abstract: this child of [01-terminal-gridscreen.md](01-terminal-gridscreen.md) fixes the byte-exact domain payloads carried in sync domain nodes. Encoding is canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md), with minimal varints, no trailing bytes, and normative enum tag order. Cell text follows the monospace cell model of [../app_sdk/01-view-tree-v1.md](../app_sdk/01-view-tree-v1.md#monospace-cell-model). Domain-type validation and pure apply are the only payload checks per SP-40 and SP-92 of [../core/04-sync-state.md](../core/04-sync-state.md).

## Domain-type registration

- GSE-1: The domain type name is `dev.lattice.terminal.grid_screen`, with versions `1` (legacy raw `GridPatch`) and `2` (framed `GridPatch` with optional `prev`-snapshot dictionary zlib compression).
- GSE-2: The type name occupies the separate type-name field and version field of a domain node, never a slash-suffixed string.
- GSE-3: Owner and replica register the same type name and version, whose snapshot validation and pure patch apply are defined below.
- GSE-4: Unknown type, wrong version, noncanonical payload, or failed validation is corruption → desync per SP-41 of [../core/04-sync-state.md](../core/04-sync-state.md).

## Canonical snapshot payload

```text
Snapshot { size: Size, rows: seq<Row>, cursor: Cursor }
Size     { cols: u32, rows: u32 }
Row      { runs: seq<Run> }
Run      { text: string, fg: Color, bg: Color, attrs: u8 }
Cursor   { row: u32, col: u32, visible: bool, shape: CursorShape, blink: bool }
```

1. Record fields encode in the order shown, and every enum encodes its tag before the variant fields.
2. Enum `Color` encodes with exactly these variants — `0 = default`, `1 = palette(u8)`, `2 = rgb { r: u8, g: u8, b: u8 }`.
3. Palette indexes `0`–`255` and RGB components are all valid byte values.
4. Enum `CursorShape` encodes with exactly these variants — `0 = default`, `1 = block`, `2 = underline`, `3 = bar`.
5. Bits of `attrs` are normative: bit 0 `bold`, bit 1 `dim`, bit 2 `italic`, bit 3 `underline`, bit 4 `inverse`.
6. Bits 5–7 of `attrs` are reserved and must be zero, and nonzero reserved bits are invalid.
7. Strings are UTF-8 with length prefix, sequences are length-prefixed, and booleans encode only `0` or `1`.
8. A snapshot is canonical only when re-encoding its decoded value yields the identical byte sequence.
9. Decode rejects non-minimal varints, unknown enum tags, invalid UTF-8, truncated fields, and trailing bytes.

## Cells, colors, and canonical rows

1. Every cell text is one extended grapheme cluster of the monospace cell model, at most `MAX_CELL_BYTES` of [../app_sdk/01-view-tree-v1.md](../app_sdk/01-view-tree-v1.md).
2. Control characters are never stored in cell text, and invalid cell text fails validation.
3. A canonical run never contains an isolated zero-width scalar that the cell model would discard, and validation rejects run text whose segmentation discards any scalar.
4. A width-2 cluster occupies its leading cell, and its continuation cell is not encoded in run text.
5. Run text is the concatenation of encoded cell clusters, with every cluster width derived by the monospace cell model.
6. Runs cover cells contiguously from column 0, and the sum of cluster widths plus implied continuations is at most `cols`.
7. Runs are nonempty, have nonempty text, and merge adjacent runs with identical `fg`, `bg`, and `attrs`.
8. A blank row has an empty run list, and a blank default cell is U+0020 with `default` colors and `attrs = 0`.
9. A row ends after its last cell that is nonblank or nondefault-styled, so trailing blank default cells are omitted.
10. The final encoded cell of a nonempty row must not be a blank default cell.
11. `rows.len() == size.rows`, `1 <= cols <= MAX_GRID_COLS`, and `1 <= rows <= MAX_GRID_ROWS`.
12. Cursor `row < size.rows` and `col < size.cols`, and cursor coordinates may name any cell including a continuation cell.
13. Snapshot payload bytes are at most `MAX_GRID_SNAPSHOT_BYTES`, and every validation violation rejects the payload.

## Snapshot byte budget

| Part | Worst-case bytes |
|---|---:|
| One run: 32-byte text plus length byte, two RGB colors, attrs | `1 + 32 + 4 + 4 + 1 = 42` |
| One row: 256 runs plus sequence length prefix | `2 + 256 × 42 = 10,754` |
| All rows: 96 rows plus sequence length prefix | `1 + 96 × 10,754 = 1,032,385` |
| `size` plus `cursor` | `3 + 6 = 9` |
| Canonical snapshot total | `1,032,394` |

- GSE-5: `MAX_GRID_SNAPSHOT_BYTES` is `1,032,512`, above the `1,032,394` worst-case snapshot.
- GSE-6: `MAX_GRID_PATCH_BYTES` is `1,032,512`, above the `1,032,396` worst-case single-`replace` patch.
- GSE-7: The cell byte cap is `MAX_CELL_BYTES` of view-tree v1, and the snapshot table holds the worst-case style overhead.
- GSE-8: The terminal state envelope around a maximum snapshot stays within `MAX_STATE_BYTES` of [../app_sdk/15-wasm-runtime-wit.md](../app_sdk/15-wasm-runtime-wit.md).
- GSE-9: With `MAX_TITLE_BYTES` 1,024 and the terminal metadata fields, the maximum terminal state root is 1,033,611 bytes.

## Canonical `GridPatch` payload

```text
GridPatch { ops: seq<GridOp> }
GridOp = 0 = write { row: u32, col: u32, len: u32, runs: seq<Run> }
       | 1 = erase { row: u32, col: u32, len: u32 }
       | 2 = scroll_up { top: u32, bottom: u32, n: u32 }
       | 3 = scroll_down { top: u32, bottom: u32, n: u32 }
       | 4 = clear
       | 5 = set_cursor { cursor: Cursor }
       | 6 = replace { snapshot: Snapshot }
```

1. Enum `GridOp` encodes with exactly the tags and field order shown above.
2. `ops` holds `1..=MAX_GRID_PATCH_OPS` ops, and the encoded patch is at most `MAX_GRID_PATCH_BYTES`.
3. A patch containing `replace` has exactly one op, `replace`, and geometry changes only through `replace`.
4. `write` and `erase` require `row < rows`, `col < cols`, `len > 0`, and `col + len <= cols`.
5. `write` runs cover exactly `len` cells, have canonical merge and nonempty rules, and retain trailing blank cells inside the span.
6. `write` and `erase` spanning either half of a wide glyph blank the untouched half before or after writing.
7. `scroll_up` and `scroll_down` require `top <= bottom < rows` and `n > 0`, copying as if through a temporary grid.
8. `scroll_up` moves row `r + n` to `r` inside the region and fills the remaining bottom rows with blank rows.
9. `scroll_down` moves row `r - n` to `r` inside the region and fills the remaining top rows with blank rows.
10. `n` at least the region height blanks the whole region, and rows outside the region stay unchanged.
11. `clear` resets every cell to blank default without changing size or cursor.
12. `set_cursor` validates the cursor against current size, and no `GridOp` except `replace` changes geometry or size.
13. Apply runs ops in order on a copy, validates the resulting canonical snapshot, and returns its encoding or `None`.
14. Any invalid op, failed result validation, or noncanonical state or patch makes the whole apply fail with no partial state.
15. Applying `replace(snapshot)` returns the canonical encoding of `snapshot` unchanged.

## Version 2 framed `GridPatch` payload

Domain version `2` keeps the exact canonical `Snapshot` payload of version `1` and wraps the `GridPatch` domain-patch payload in a 1-byte framing tag:

| Tag | Meaning |
|---|---|
| `0x00` | Raw canonical version-1 `GridPatch` bytes follow immediately |
| `0x01` | Zlib stream (RFC 1950, compression level 6) of canonical version-1 `GridPatch` bytes using the prior canonical `Snapshot` bytes as preset dictionary (`FDICT`) |

1. The owner emits `0x01` only when `1 + compressed.len() < 1 + raw.len()` and `1 + compressed.len() <= MAX_GRID_PATCH_BYTES`; otherwise it emits `0x00`.
2. Decoding rejects an unknown tag, an empty payload, any payload exceeding `MAX_GRID_PATCH_BYTES`, any noncanonical `0x01` payload whose framed size is not strictly smaller than `1 + raw.len()`, any zlib stream whose decompressed output exceeds `MAX_GRID_PATCH_BYTES`, or any trailing bytes after the zlib stream.
3. Version `1` remains unchanged and registers only raw canonical `GridPatch` payloads.

## Open questions

- None in version 1.
