# Terminal copy and clipboard

Status: draft
Owns: the terminal's wrapped-row facts, copied text, the life of a copy, and clipboard writes requested by programs.

Abstract: this child of [01-terminal-shell.md](01-terminal-shell.md) defines what text a selection of [01-terminal-viewport.md](01-terminal-viewport.md) copies and when it reaches the clipboard.

## Wrapped rows

- TV-47: A row that auto-wrapped carries the column count at which it wrapped, and `0` marks a row that did not.
- TV-48: A resize that cuts text off a row, or removes the row below it, sets its wrap width to `0`.
- TV-49: Erasing a whole row sets the wrap width of the row above it to `0`, including a row already in scrollback.
- TV-50: After `CUP`, `HVP`, or `VPA` moves the cursor to another row, printing at column `0` does the same.
- TV-63: After `CUP`, `HVP`, or `VPA`, even to the same row, erasing from column `0` does the same.
- TV-51: Any other row move ends TV-50 and TV-63, so a shell redrawing a wrapped line with relative moves keeps it one line.
- TV-52: Inserting, deleting, or scrolling rows sets the wrap width of a row that loses its next row to `0`.

## Copy

- TV-27: The viewer's copy chord is the `Key` event `meta+c`, which the host sends for the user's copy binding of [../ui/11-shortcuts.md](../ui/11-shortcuts.md).
- TV-28: The copy chord with a selection calls `write_clipboard` with the selected text and keeps the selection.
- TV-45: A copied text of only spaces and LF is not written.
- TV-29: The copy chord without a selection does nothing and is not delivered to the program.
- TV-30: Copied rows drop trailing blanks and join with LF, except that a wrapped row is padded to its wrap width and joins the next row with nothing.
- TV-46: A real space in the last column of the wrap width before a width-2 cell is not kept.
- TV-31: A copy reads its history rows from the runner, not from the cache, and writes when it has every row.
- TV-32: A copy over `MAX_CLIPBOARD_TEXT_BYTES` writes nothing and sends `notify`, titled `Selection not copied`, with body `The selected text is over 64 KB.`

## A copy that cannot finish

A copy waiting for rows ends with `notify`, titled `Selection not copied`, body `Some of the selected text is no longer available.`

- TV-53: A result for a replaced copy only asks again for the current one.
- TV-54: A failed or refused query, an epoch change, or a missing row ends the copy with that notice, sent by the same call.
- TV-55: A press, delivered key, paste, or program clipboard write ends a waiting copy the same way.
- TV-56: A copy that ends during `load` sends it from the next `handle` or `query-result` call without a notice of its own.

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
    H->>H: check focus, write, report
```

- TV-33: `OSC 52 ; <targets> ; <base64>` with target `c` or empty stores the decoded text in runner memory and increments `clipboard_seq`.
- TV-34: A read request `?`, invalid base64, invalid UTF-8, empty text, or text over `MAX_CLIPBOARD_TEXT_BYTES` is ignored without a reply.
- TV-35: The clipboard text never enters synchronized state.
- TV-36: The first state a viewer loads sets its baseline, and only a later increase of `clipboard_seq` starts a query.
- TV-57: The first state after a resubscribe sets a new baseline, so a write made during a disconnect is not applied.
- TV-38: The host reports every write it passes to the platform clipboard with the notice of [../ui/12-terminal-overlays.md](../ui/12-terminal-overlays.md).
- TV-37: A user or program write from an unfocused terminal is dropped per EF-30 and EF-31 of [../app_sdk/08-effects.md](../app_sdk/08-effects.md).

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_CLIPBOARD_TEXT_BYTES` | longest clipboard text: `MAX_EFFECT_PAYLOAD_BYTES` less its 3-byte length prefix | 65,533 |

## Open questions
- TBD: which host signal tells a viewer of a resubscribe? Until one exists, TV-57 is not met.
