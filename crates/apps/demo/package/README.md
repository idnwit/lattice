# lattice-demo-package

Built-in `dev.lattice.demo` package: the committed runner and viewer
components plus the identity metadata a host needs to load them. The crate
exposes plain bytes and ids only; host crates wrap them into their own
package types, so apps never depend on hosts.

## Usage

```rust
use lattice_demo_package::{
    APP_ID, PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION, VIEWER_COMPONENT, demo_registry,
};

assert_eq!(APP_ID, "dev.lattice.demo");
assert_eq!(SCHEMA_VERSION, 1);
assert!(PACKAGE_ID.starts_with(APP_ID));
assert!(!RUNNER_COMPONENT.is_empty() && !VIEWER_COMPONENT.is_empty());
let _registry = demo_registry();
```

A worker host compiles `RUNNER_COMPONENT` with its WASM engine and builds its
package record from `APP_ID`, `PACKAGE_ID`, `SCHEMA_VERSION`, and
`demo_registry`. A deck compiles `VIEWER_COMPONENT` the same way.

## Design

- `APP_ID` and `SCHEMA_VERSION` come from `docs/specs/apps/00-demo.md`
  (DEMO-13).
- `PACKAGE_ID` is provisional: the app id plus this crate's version.
  TBD: which canonical package bytes does the PP-2 content hash cover?
- `demo_registry` is re-exported from `lattice-demo-common`, the same
  schema the runner guest validates against.
- `components/` holds the `lattice:app@1.0.0` components built from
  `lattice-demo-runner` and `lattice-demo-viewer`. Once they become package
  files, PP-26 names them `runner.wasm` and `viewer.wasm`.
- A test reads `cargo metadata` and proves DEMO-9 (view-tree, input-event,
  and state-node contracts only): the guest crates depend only on
  `lattice-app-guest`, `lattice-view-tree`, `lattice-input-events`,
  `lattice-sync-state`, and `lattice-demo-common`. The guest SDK re-exports
  those contracts and reads the WIT snapshot from
  `crates/app-sdk/wasm-runtime/wit` by path; nothing has a Cargo edge to
  `lattice-wasm-runtime`.
- A second test proves the runner and viewer export through
  `lattice-app-guest` and none of the guest crates depends on `wit-bindgen`
  directly.

## Regeneration

```sh
rustup target add wasm32-unknown-unknown
crates/apps/demo/package/regen.sh
```

The script builds both guests for `wasm32-unknown-unknown` with the pinned
`rust-toolchain.toml` toolchain and `--locked`, then encodes each core module
with the `wit-component = =0.262.0` encoder from
`crates/hosts/wasm-engine/fixtures/componentize`. It remaps host paths, so a
clean rebuild is byte-identical. Scratch output goes to
`.generated/demo-package/`.

The script appends its flags to any existing `RUSTFLAGS`. It then records
`components/SOURCE_HASH`, a BLAKE3 hash over two parts:

1. Every file under the demo `common`, `runner`, and `viewer` crates,
   `lattice-app-guest`, `lattice-view-tree`, `lattice-input-events`,
   `lattice-sync-state`, the WIT snapshot directory, the encoder fixture,
   the root `Cargo.toml`, `rust-toolchain.toml`, and `.cargo/config.toml`
   when present. Each file contributes its repo-relative path, a NUL byte,
   its length as u64 little-endian, and its bytes, in sorted path order.
2. The bytes `lock` and NUL, then one sorted line per package in the
   guests' non-dev `wasm32-unknown-unknown` dependency closure:
   `name@version source`, with `path` as the source of path packages.

Only that closure of `Cargo.lock` is hashed, so unrelated lockfile changes
need no regen.

The `source_hash` test recomputes that hash offline and fails with
`run crates/apps/demo/package/regen.sh` when sources drift. Other tests check
the component preamble and a size bound; no test rebuilds the components.
