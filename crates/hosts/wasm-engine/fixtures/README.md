# Test fixtures

Small WASM component binaries under `bin/` are checked-in test fixtures of
the `lattice-wasm-engine` integration tests. They are data, not product code;
the workspace never builds or runs them outside those tests.

## Layout

- `guests/` — one minimal Rust `cdylib` crate per fixture. `runner` and
  `viewer` implement the exact `lattice:app@1.0.0` worlds from
  `crates/app-sdk/wasm-runtime/wit` and expose input-selected misbehavior
  (traps, loops, memory growth, oversized or invalid outputs) so host tests
  can drive every failure class. The other guests are deliberate contract
  violations: a runtime function import, a missing required export,
  mistyped function results, parameters, and records, plus an additive
  later-minor export.
- `guests/additive-viewer` predates the R9 `lattice:app@1.1.0` worlds: it
  declares `api = 1.1.0` with only the 1.0.0 exports plus `extra`, which the
  new spec rejects because 1.1.0 viewers require the new host imports and
  exports. Implementation work must replace it with a conforming 1.1.0 viewer
  and regenerate `bin/additive-viewer.component.wasm`.
- `componentize/` — tiny encoder tool wrapping `wit-component`'s
  `ComponentEncoder`; it turns a wit-bindgen core module into a component.
- `bin/` — the committed `.component.wasm` artifacts the tests embed.
- `regen.sh` — full regeneration pipeline.

## Regeneration

```sh
rustup target add wasm32-unknown-unknown
./regen.sh
```

The pipeline matches the proven `.generated/wasm-spike` spike: build each
guest with `wit-bindgen = =0.63.0` for `wasm32-unknown-unknown`, then encode
with `wit-component = =0.262.0`. Naive `wasm32-wasip2` output is unsuitable
because it drags in WASI runtime imports, which v1 forbids.

Fixtures are checked in because regenerating them requires the wasm32 target
and a guest toolchain that contract and host tests should not depend on.
The binaries are small (tens of kilobytes) and change only when the WIT
snapshot or the fixture behaviors change, both rare and reviewable events.
