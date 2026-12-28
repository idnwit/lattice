# lattice-terminal-common

Pure logic of the built-in `dev.lattice.terminal` app shared by its WASM
runner and viewer guests.

## State

`TerminalState` is the validated `terminal_state` object of seven fields: the
GridScreen domain node `dev.lattice.terminal.grid_screen` v2, sanitized title,
mouse mode token, `terminal_scrollback_meta` object, `alternate_screen`,
`wrap_widths`, and `clipboard_seq`. [`terminal_registry`] registers both
objects and the stream validator.

## RPC and actions

`rpc` encodes and strictly decodes the canonical postcard payloads of
`docs/specs/apps/01-terminal-shell-rpc.md`: key, paste, mouse, resize, and the
`scrollback_before` and `clipboard_text` queries and results.

## Runner logic

`RunnerLogic` drives an emulator over PTY output, process events, actions, and
both queries, returning effects for the runner guest to execute. A held
synchronized update keeps the published screen with its row facts.

## Viewer logic

`ViewerLogic` implements `docs/specs/apps/01-terminal-viewport.md` without a
host. It shows the `TerminalView` widget and keeps one viewer's scroll
position, selection, and history cache. Each call returns [`Outputs`]: intents,
at most one query, clipboard text, and a notice for the adapter to hand to the
host. `settings_changed` takes the host's `SettingsSnapshot` bytes and applies
the font size (`docs/specs/apps/01-terminal-settings.md`).

| Module of `viewer` | Holds |
|---|---|
| `routing` | The key, pointer, and wheel routing table |
| `viewport` | Scroll position over row identities |
| `cache` | Bounded history rows and the next page wanted |
| `selection` | Anchors, wide-cell snapping, and copied text |
| `copy` | Rows gathered for one copy, within the effect bound |
| `units` | Words and logical lines of double and triple clicks |
| `input`, `query`, `render` | Event handling, query results, and view-tree mapping |

Copy follows `docs/specs/apps/01-terminal-copy.md`. A copy that is over the
effect bound, loses rows, or is overtaken by later input writes nothing and
asks for a notice. A copy of only blanks writes nothing.
