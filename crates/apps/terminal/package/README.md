# lattice-terminal-package

Built-in `dev.lattice.terminal` package: the authored `manifest.toml`,
committed runner and viewer components, the canonical package built from
them, and the state registry hosts use to validate terminal state.

The manifest is `lattice:app@1.1.0` in pane mode with the `shell` spawn
template `argv = ["$SHELL", "-l"]`, the `font_size` (8–32, default 13)
and `scroll_speed` (25–400 percent, default 100) settings of scope `user`, and the `scrollback_before` and `clipboard_text` queries.

## Regeneration

```sh
rustup target add wasm32-unknown-unknown
crates/apps/terminal/package/regen.sh
```

The script builds both guests for `wasm32-unknown-unknown` with the pinned
toolchain and componentizes them with the wasm-engine fixture encoder, then
writes `components/terminal.package` and `components/terminal.package.id`.
Scratch output goes to `.generated/terminal-package/`.
