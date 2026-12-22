# lattice-terminal-common

Pure logic of the built-in `dev.lattice.terminal` app shared by its WASM
runner and viewer guests.

## State

`TerminalState` is the validated `terminal_state` object of seven fields: the
GridScreen domain node `dev.lattice.terminal.grid_screen` v2, sanitized title,
mouse mode token, `terminal_scrollback_meta` object, `alternate_screen`,
`wrapped_rows`, and `clipboard_seq`. [`terminal_registry`] registers both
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
at most one query, and clipboard text for the adapter to hand to the host.

| Module of `viewer` | Holds |
|---|---|
| `routing` | The key, pointer, and wheel routing table |
| `viewport` | Scroll position over row identities |
| `cache` | Bounded history rows and the next page wanted |
| `selection` | Anchors, wide-cell snapping, and copied text |
| `copy` | Rows gathered for one copy, within the effect bound |
| `input`, `query`, `render` | Event handling, query results, and view-tree mapping |

A copy over the effect bound writes nothing. The viewer does not yet report
it, and it does not yet select by double or triple click.
