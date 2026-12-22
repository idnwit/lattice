# lattice-terminal-runner

WASM runner-world guest for `dev.lattice.terminal`. It wraps
[`lattice_terminal_common::RunnerLogic`] and maps its effects to the
`lattice:app@1.1.0` process-host calls: spawn the declared `shell` template,
write PTY input, resize, finish on shell exit, and serve the
`scrollback_before` and `clipboard_text` queries. A query reply that the full
process input queue cannot take is dropped.
