# lattice-terminal-common

Pure logic of the built-in `dev.lattice.terminal` app shared by its WASM
runner and viewer guests.

## State

`TerminalState` is the validated `terminal_state` object: the GridScreen
domain node `dev.lattice.terminal.grid_screen` v1, sanitized title, mouse mode
token, and `terminal_scrollback_meta` object. [`terminal_registry`] registers
both objects and the stream validator.

## RPC and actions

`rpc` encodes and strictly decodes the canonical postcard payloads of
`docs/specs/apps/01-terminal-shell-rpc.md`: key, paste, mouse, resize, and
`scrollback_before` query/result.

## Guest logic

`RunnerLogic` drives an emulator over PTY output, process events, actions,
and scrollback queries, returning effects for the runner guest to execute.
`ViewerLogic` maps committed terminal state to the v1 `Terminal` view-tree
widget and input events to terminal actions.
