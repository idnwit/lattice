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
- VT-73: While a drag is above or below the grid, the host sends `DRAG_SCROLL_WHEELS` wheel events at that cell every `DRAG_SCROLL_INTERVAL`.
- VT-74: It repeats only while `selection` is present, with `wheel_up` above the grid and `wheel_down` below it.
- VT-82: A deck older than `TerminalView` cannot show terminals created by a terminal package that renders `TerminalView`.
- VT-77: A release outside the deck window ends the drag like any release.
- VT-78: When a drag ends without a release, the host sends one `release` at the last reported cell to the drag's own node and worker.
- VT-79: A drag ends that way on losing node focus, window activation, its release, or its shown node.
- VT-81: A pointer with a button down that no drag owns sends no motion.
- VT-80: VT-71, VT-72, VT-77 to VT-79, VT-81, VT-83 to VT-94, and VT-97 to VT-100 apply to `terminal` nodes too.

## Scroll distance

The host turns native scroll events into wheel events by distance, so the speed follows the device and not its event rate.
The scroll speed is a percentage that the deck supplies.

| Native delta | Distance |
|---|---|
| Pixels | Delta divided by the measured cell height, or by the cell width when horizontal |
| Lines, except on macOS | One row or column per line |
| Lines on macOS | Magnitude raised to at least `1`, then times `MACOS_LINE_ROWS` |

| Axis | Positive | Negative | Most wheel events per scroll event |
|---|---|---|---|
| Vertical | `wheel_up` | `wheel_down` | `rows` of the node |
| Horizontal | `wheel_left` | `wheel_right` | `cols` of the node |

- VT-83: The host adds each scroll delta over a focused node's grid to that node's distance on one axis.
- VT-84: That axis is the one with the larger delta, and vertical on a tie.
- VT-85: Each whole row or column of distance sends one wheel event at the pointed cell.
- VT-86: The signed fraction left over stays on its axis for the next delta.
- VT-87: The start of a touch gesture clears both fractions before its own delta counts.
- VT-88: A delta that reverses the direction of its axis clears that axis's fraction first.
- VT-89: Losing node focus or no longer being shown, also by a worker change, clears both fractions.
- VT-90: A scroll event with a non-finite delta, or with no delta, adds no distance.
- VT-91: The host consumes every scroll event over a focused node's grid, even when it sends no wheel event.
- VT-92: One scroll event sends at most the number of wheel events in the axis table.
- VT-93: Whole rows or columns over that bound are dropped and never sent later.
- VT-94: That bound never exceeds `IE_MAX_PENDING_EVENTS` of [02-input-events-v1.md](02-input-events-v1.md).
- VT-97: The host multiplies each distance of the delta table by the scroll speed before adding it.
- VT-98: One scroll speed, `100` percent by default, applies to every node, whatever package renders it.
- VT-99: A changed scroll speed applies from the next delta and keeps both fractions.
- VT-100: The scroll speed does not change the repeated wheel events of VT-73.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `DRAG_SCROLL_INTERVAL` | time between repeated wheel events of a drag | 50 ms |
| `DRAG_SCROLL_WHEELS` | wheel events of a drag per interval | 3 |
| `MACOS_LINE_ROWS` | rows or columns per line of a macOS scroll delta | 3 |

## Open questions

- None in version 1.
