# Crash fixtures

Test-only WASM components for the `lattice-deck-session` viewer trap tests
(`../viewer_trap.rs`). They are data, not product code: no package ships them
and the workspace never builds them.

## Layout

- `guests/render-trap-viewer/` — standalone Rust `cdylib` implementing the
  exact `lattice:app@1.0.0` viewer world from
  `crates/app-sdk/wasm-runtime/wit`. `load` accepts any state and `handle`
  returns no actions, but every `render` panics.
- `guests/load-trap-viewer/` — the same world, but every `load` panics.
- `bin/` — the committed `.component.wasm` artifacts the tests embed.
- `regen.sh` — regeneration pipeline.

## Regeneration

```sh
rustup target add wasm32-unknown-unknown
./regen.sh
```

The script builds each guest with `wit-bindgen = =0.63.0` for
`wasm32-unknown-unknown` and encodes it with the shared
`crates/hosts/wasm-engine/fixtures/componentize` encoder. Host paths are
remapped so the binaries embed no machine layout. Rerun it whenever a guest
or the WIT snapshot changes.
