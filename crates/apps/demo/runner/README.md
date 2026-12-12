# lattice-demo-runner

Thin WASM `cdylib` guest exporting the `runner` world of `lattice:app@1.0.0`.

All demo behavior lives in `lattice-demo-common`; this crate only adapts generated WIT calls to that pure logic.
