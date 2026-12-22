# lattice-terminal-viewer

WASM viewer-world guest for `dev.lattice.terminal`. It wraps
[`lattice_terminal_common::ViewerLogic`]: it renders the `TerminalView`
widget with the R9 default font size, returns terminal intents, queues the
`scrollback_before` and `clipboard_text` queries, and requests
`write_clipboard` and `notify`.
