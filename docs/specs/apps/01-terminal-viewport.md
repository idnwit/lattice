# Terminal viewport, selection, and copy

Status: draft
Owns: the terminal viewer's scroll position, history paging, local selection, and wheel routing.

Abstract: this child of [01-terminal-shell.md](01-terminal-shell.md) defines what the viewer does locally with rows it already has or can query. Scroll position and selection belong to one viewer and are never synchronized. Copied text and program clipboard writes are [01-terminal-copy.md](01-terminal-copy.md). The widget that carries them to the host is [../app_sdk/01-view-tree-terminal-view.md](../app_sdk/01-view-tree-terminal-view.md).

## Row identity

- TV-1: A scrollback row is identified by its sequence number.
- TV-2: Visible main-screen row `r` has the identity `scrollback_meta.next_seq + r`.
- TV-3: Alternate-screen rows have no history, and their identity is the row index alone.

## Pointer and wheel routing

The first matching row decides, except that a wheel during a local drag follows TV-24. The viewer reads `mouse_mode` and `alternate_screen` from committed state.

| Condition | Left drag | Wheel |
|---|---|---|
| `shift` held | Local selection | Viewer scroll on the main screen, ignored on the alternate screen |
| `mouse_mode` is not `none` | `mouse` intent | `mouse` intent |
| Alternate screen | Local selection | `WHEEL_ROWS` arrow keys in the wheel direction |
| Main screen | Local selection | Viewer scroll by `WHEEL_ROWS` |

- TV-4: `Shift+PageUp` and `Shift+PageDown` scroll the main screen by one viewport minus one row.
- TV-5: `Shift+Home` scrolls to the oldest retained row, and `Shift+End` returns to the live screen.
- TV-6: On the alternate screen those four keys pass to the program.

## Mixed versions

A terminal keeps the package that created it, and `WHEEL_ROWS` was 3 in packages for decks without VT-83 of [../app_sdk/01-view-tree-terminal-view.md](../app_sdk/01-view-tree-terminal-view.md).

| Deck | `WHEEL_ROWS` of the package | History and alternate-screen scrolling |
|---|---|---|
| With VT-83 | 1 | The distance of VT-83 |
| With VT-83 | 3 | Three times that distance |
| Without VT-83 | 1 | One row or arrow key per native scroll event |

- TV-65: The threefold distance lasts until that terminal is closed.
- TV-66: Neither the deck nor the viewer corrects a mixed pair.

## A lost release

A program holds a button from the `press` sent to it until the `release` sent to it.

- TV-59: A `motion` with button `none` ends a local drag and keeps the selection unchanged.
- TV-60: While `mouse_mode` is not `none`, such a motion first sends a `release` for each held button.
- TV-61: A `release` of a held button reaches the program whatever `shift` says.
- TV-62: A `release` of a button the program does not hold is never sent.

## Scroll position

| State | Shown rows | New output |
|---|---|---|
| Live | The committed screen | Follows |
| Scrolled | Fixed row identities | Increases `new_rows` and moves nothing |

- TV-7: The viewer enters `scrolled` when its first shown row is older than the first live row.
- TV-8: Scrolling down to the last live row returns to `live`.
- TV-9: Any key except the scroll keys and the copy chord, and any paste, returns to `live` and is then delivered.
- TV-10: A `Press` on the terminal node returns to `live` and sends no intent.
- TV-11: Entering the alternate screen, an epoch change, or a changed column count returns to `live`.
- TV-12: A trimmed row moves the position to `oldest_seq`.
- TV-13: `new_rows` counts rows appended to scrollback since the viewer left `live`.
- TV-14: The cursor is hidden while the viewer is scrolled.

## History paging

- TV-15: The viewer requests pages with `scrollback_before` and keeps at most one query pending.
- TV-16: It requests the next older page when fewer than one viewport of cached rows remain above the shown rows.
- TV-17: A row not yet cached renders blank until its page arrives.
- TV-18: The cache holds at most `MAX_CACHED_ROWS` rows and evicts the rows farthest from the shown rows.
- TV-19: A `bad_epoch` response clears the cache and returns to `live`.
- TV-64: A change of live row `0` or `next_seq` drops a cached wrapped row just above the screen.

## Selection

| Gesture | Selects |
|---|---|
| Drag | Cells from press to pointer; a motion at the press cell selects that cell |
| Double click | One word |
| Triple click | One logical line |
| `Shift` + click | Extends the current selection |

- TV-20: A selection is anchored to row identities, so scrolling and new output do not move it.
- TV-21: A selection boundary never splits a width-2 cell.
- TV-22: A word is a maximal run, in one logical line, of cells neither whitespace nor in `WORD_BREAKS`.
- TV-23: A logical line joins each row of nonzero wrap width (TV-47) with the row that follows it.
- TV-42: A word or line ends where the next row is not cached.
- TV-58: A word search looks at most `MAX_WORD_ROWS` rows before and after the clicked row.
- TV-24: A `wheel` event during a local drag scrolls the main screen and extends the selection to its cell.
- TV-43: A wheel event during a local drag never reaches the program.
- TV-25: A new press, a delivered key, or a change to a selected row's content clears the selection.
- TV-26: Selecting never writes the clipboard.
- TV-39: A `multi_press` of count `2` selects the word at its cell, and `3` selects the logical line.
- TV-44: A count of `2` on whitespace or a `WORD_BREAKS` cell selects nothing.
- TV-40: The viewer applies `multi_press` only during a local drag, so a program that owns the mouse gets no selection.
- TV-41: Dragging after a `multi_press` extends the selection by whole words or logical lines.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `WHEEL_ROWS` | rows or arrow keys per wheel event | 1 |
| `MAX_CACHED_ROWS` | history rows kept by one viewer | 2,048 |
| `MAX_WORD_ROWS` | rows a word search looks at on each side of the click | 64 |
| `WORD_BREAKS` | characters that end a word | `"`, `'`, `` ` ``, `(`, `)`, `[`, `]`, `{`, `}`, `<`, `>`, `,`, `;`, `\|` |

## Open questions
- None in version 1.
