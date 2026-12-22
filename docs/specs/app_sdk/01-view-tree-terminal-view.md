# View tree `TerminalView` widget

Status: draft
Owns: the additive `TerminalView` widget schema, its scroll and selection properties, validation bounds, rendering, and input semantics.

Abstract: this child of [01-view-tree.md](01-view-tree.md) appends `TerminalView` at variant index `9` of `Widget` in vocabulary version `1`. It is `Terminal` plus a scroll position and a selection that the viewer owns and the host draws. Existing variants and packages remain unchanged.

## Wire schema

- VT-64: `Widget` appends `9 = terminal_view` after `8 = tree_row` without changing any earlier variant index.
- VT-65: `TerminalView` is accepted only in vocabulary version `1` or later.

```text
Widget v1 appends:
9 = terminal_view { cols: u32, rows: u32, lines: seq<Line>, cursor: TerminalCursor, font_size: u32,
                    scrolled_rows: u32, new_rows: u32, selection: option<CellRange> }
CellRange { start_row: u32, start_col: u32, end_row: u32, end_col: u32 }
```

## Validation and bounds

| Field | Rule |
|---|---|
| `cols` to `font_size` | Same checks as `terminal` in [01-view-tree-v1.md](01-view-tree-v1.md) |
| `scrolled_rows` | Rows between the first shown row and the first live row, `0` when live |
| `new_rows` | Must be `0` when `scrolled_rows` is `0` |
| `selection` | Visible part only; rows below `rows`, columns at most `cols`, start before end in reading order, `end_col` exclusive |

## Rendering

- VT-66: `TerminalView` renders and resizes exactly as `Terminal` does, including VT-62 and VT-63.
- VT-67: Selected cells are filled with the `accent/border` token and keep their run tones.
- VT-68: A row fully inside a multi-row selection fills to the grid edge.
- VT-75: A selected cell whose tone has less than 4.5:1 contrast on the fill draws in the `fg` token.
- VT-76: The `dim` alpha counts toward that contrast, and a replaced cell is not dimmed.
- VT-69: The host shows the scroll indicator of [../ui/12-terminal-overlays.md](../ui/12-terminal-overlays.md) while `new_rows` is not `0`.

## Input

- VT-70: `TerminalView` accepts every event kind of `Terminal`, `multi_press`, and `Press` when the scroll indicator is activated.
- VT-71: The host sends pointer motion only when the pointed cell changes or a drag leaves the grid.
- VT-72: While a button pressed inside the grid stays down, a pointer outside the grid reports the nearest edge cell.
- VT-73: While a drag holds the pointer above or below the grid, the host repeats a wheel event at that cell every `DRAG_SCROLL_INTERVAL`.
- VT-74: It repeats only while `selection` is present, with `wheel_up` above the grid and `wheel_down` below it.
- VT-82: A deck older than `TerminalView` cannot show terminals created by a terminal package that renders `TerminalView`.
- VT-77: A release outside the deck window ends the drag like any release.
- VT-78: When a drag ends without a release, the host sends one `release` at the last reported cell to the drag's own node and worker.
- VT-79: A drag ends that way on losing node focus, window activation, its release, or its shown node.
- VT-81: A pointer with a button down that no drag owns sends no motion.
- VT-80: VT-71, VT-72, VT-77 to VT-79, and VT-81 apply to `terminal` nodes too.

| Constant | Meaning | Value |
|---|---|---|
| `DRAG_SCROLL_INTERVAL` | time between repeated wheel events of a drag | 50 ms |

## Open questions

- None in version 1.
