# Crash fixtures

Test-only WASM components for the `lattice-app-host` crash isolation tests
(`../crash_isolation.rs`). They are data, not product code: no package ships
them and the workspace never builds them.

## Layout

- `guests/crash-runner/` — standalone Rust `cdylib` implementing the exact
  `lattice:app@1.0.0` runner world from `crates/app-sdk/wasm-runtime/wit`.
  Its state is one sync-state string leaf naming the armed mode. Intent
  `arm_loop`, `arm_grow`, or `arm_panic` commits that mode. Intent `crash`
  and every later `load` of an armed state then loop forever, grow memory
  past the 64 MiB instance cap, or panic.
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
