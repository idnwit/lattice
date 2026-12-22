# Terminal viewport, selection, and copy

Status: draft
Owns: the terminal viewer's scroll position, history paging, local selection, copied text, wheel routing, and clipboard writes requested by programs.

Abstract: this child of [01-terminal-shell.md](01-terminal-shell.md) defines what the viewer does locally with rows it already has or can query. Scroll position and selection belong to one viewer and are never synchronized. The widget that carries them to the host is [../app_sdk/01-view-tree-terminal-view.md](../app_sdk/01-view-tree-terminal-view.md).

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

## Selection

| Gesture | Selects |
|---|---|
| Drag | Cells from press to pointer |
| Double click | One word |
| Triple click | One logical line |
| `Shift` + click | Extends the current selection |

- TV-20: A selection is anchored to row identities, so scrolling and new output do not move it.
- TV-21: A selection boundary never splits a width-2 cell.
- TV-22: A word is a maximal run, in one logical line, of cells neither whitespace nor in `WORD_BREAKS`.
- TV-23: A logical line joins rows whose `wrapped` flag is set with the row that follows each of them.
- TV-42: A word or line ends where the next row is not cached.
- TV-24: A `wheel` event during a local drag scrolls the main screen and extends the selection to its cell.
- TV-43: A wheel event during a local drag never reaches the program.
- TV-25: A new press, a delivered key, or a change to a selected row's content clears the selection.
- TV-26: Selecting never writes the clipboard.
- TV-39: A `multi_press` of count `2` selects the word at its cell, and `3` selects the logical line.
- TV-44: A count of `2` on whitespace or a `WORD_BREAKS` cell selects nothing.
- TV-40: The viewer applies `multi_press` only during a local drag, so a program that owns the mouse gets no selection.
- TV-41: Dragging after a `multi_press` extends the selection by whole words or logical lines.

## Copy

- TV-27: The viewer's copy chord is the `Key` event `meta+c`, which the host sends for the user's copy binding of [../ui/11-shortcuts.md](../ui/11-shortcuts.md).
- TV-28: The copy chord with a selection calls `write_clipboard` with the selected text and keeps the selection.
- TV-45: A copied text of only spaces and LF is not written.
- TV-29: The copy chord without a selection does nothing and is not delivered to the program.
- TV-30: Copied rows drop trailing blanks and join with LF, except that a `wrapped` row joins the next row with nothing.
- TV-46: A real space in the last column of a `wrapped` row before a width-2 cell is not kept.
- TV-31: A selection whose rows are not all cached is fetched before the text is written.
- TV-32: A copy over `MAX_CLIPBOARD_TEXT_BYTES` writes nothing and sends `notify`, titled `Selection not copied`, with body `The selected text is over 64 KB.`

## Clipboard writes from programs

```mermaid
sequenceDiagram
    participant P as Program
    participant R as Runner
    participant V as Viewer
    participant H as Deck host
    P->>R: OSC 52 write
    R->>V: state with clipboard_seq + 1
    V->>R: clipboard_text query
    R-->>V: text
    V->>H: write_clipboard effect
    H->>H: check focus, write, confirm
```

- TV-33: `OSC 52 ; <targets> ; <base64>` with target `c` or empty stores the decoded text in runner memory and increments `clipboard_seq`.
- TV-34: A read request `?`, invalid base64, invalid UTF-8, empty text, or text over `MAX_CLIPBOARD_TEXT_BYTES` is ignored without a reply.
- TV-35: The clipboard text never enters synchronized state.
- TV-36: The first state a viewer loads sets its baseline, and only a later increase of `clipboard_seq` starts a query.
- TV-38: The host confirms every clipboard write with the notice of [../ui/12-terminal-overlays.md](../ui/12-terminal-overlays.md).
- TV-37: The deck host drops a `write_clipboard` effect from an instance whose placement is not focused.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `WHEEL_ROWS` | rows or arrow keys per wheel event | 3 |
| `MAX_CACHED_ROWS` | history rows kept by one viewer | 2,048 |
| `MAX_CLIPBOARD_TEXT_BYTES` | longest clipboard text: `MAX_EFFECT_PAYLOAD_BYTES` less its 3-byte length prefix | 65,533 |
| `WORD_BREAKS` | characters that end a word | `"`, `'`, `` ` ``, `(`, `)`, `[`, `]`, `{`, `}`, `<`, `>`, `,`, `;`, `\|` |

## Open questions
- None in version 1.
