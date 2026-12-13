# lattice-demo-viewer

Thin WASM `cdylib` guest exporting the `viewer` world of `lattice:app@1.0.0`.

All demo behavior lives in `lattice-demo-common`; this crate only implements the `lattice-app-guest` `Viewer` trait over that pure logic and invokes `export_viewer!`. It forbids unsafe code and has no `wit-bindgen` dependency: the SDK owns the WIT boundary.
