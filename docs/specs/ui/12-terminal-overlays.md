# 12 — Terminal overlays

Status: draft
Owns: the new-rows button and the clipboard notice drawn over a terminal pane.

Abstract: both overlays are deck chrome above the terminal grid. They never change the grid size, never enter app state, and never take keyboard focus. Their data comes from [../app_sdk/01-view-tree-terminal-view.md](../app_sdk/01-view-tree-terminal-view.md) and [../app_sdk/08-effects.md](../app_sdk/08-effects.md).

## New-rows button

- TO-1: The button appears at the bottom right of the grid while the terminal is scrolled and `new_rows` is not `0`.
- TO-2: Its label is `↓ 1 new line` or `↓ <n> new lines`.
- TO-3: Activating it sends `Press` to the terminal node, which returns to the live screen.
- TO-4: A press on the button never reaches the program or starts a selection.
- TO-11: A press on the button focuses its pane and leaves keyboard focus on the terminal.
- TO-12: The button is not a keyboard focus stop, because the scroll-to-bottom chord of [11-shortcuts.md](11-shortcuts.md) does the same.

## Clipboard notice

- TO-5: The notice reports that the deck passed the text to the platform clipboard, not that the clipboard holds it.
- TO-6: It shows a `status/live` dot and the text `Copied from <worker name> · <n> characters`, counted as Unicode scalar values.
- TO-13: One scalar value reads `1 character`.
- TO-7: The notice hides after `CLIPBOARD_NOTICE_TIME`.
- TO-8: A new write replaces the notice and restarts its time.
- TO-9: The notice appears for copies by the user and by programs, and never shows the copied text.
- TO-10: The notice ignores the pointer, so a click passes to the terminal.
- TO-14: The notice appears at the bottom right of the pane that wrote the clipboard, above the new-rows button when both show.
- TO-15: The notice goes away with its pane and does not return.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `CLIPBOARD_NOTICE_TIME` | how long the notice stays | 2 s |

## Open questions

- None in version 1.
