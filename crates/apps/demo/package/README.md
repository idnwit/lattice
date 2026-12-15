# lattice-demo-package

Built-in `dev.lattice.demo` package: the authored `manifest.toml`, the
committed runner and viewer components, the canonical package built from
them, and the identity metadata a host needs to load them. The crate
exposes plain bytes and ids only; host crates wrap them into their own
package types, so apps never depend on hosts.

## Usage

```rust
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, RUNNER_COMPONENT, SCHEMA_VERSION,
    VIEWER_COMPONENT, demo_registry,
};

assert_eq!(APP_ID, "dev.lattice.demo");
assert_eq!(SCHEMA_VERSION, 1);
assert!(!RUNNER_COMPONENT.is_empty() && !VIEWER_COMPONENT.is_empty());
assert_eq!(CANONICAL_PACKAGE_ID.len(), 64);
assert!(PACKAGE_BYTES.len() > RUNNER_COMPONENT.len() + VIEWER_COMPONENT.len());
let _registry = demo_registry();
```

A deck embeds `PACKAGE_BYTES` and offers it to its worker, which provisions
and reconciles it (`lattice-app-runtime`) and validates the demo state with
`SCHEMA_VERSION` and `demo_registry`. Host tests may still wire
`RUNNER_COMPONENT` directly under `CANONICAL_PACKAGE_ID`.

## Design

- `APP_ID` and `SCHEMA_VERSION` come from `docs/specs/apps/00-demo.md`
  (DEMO-13).
- `manifest.toml` is the authored manifest of
  `docs/specs/app_sdk/12-package-manifest.md`: worker mode, a WASM runner,
  `api` `lattice:app@1.0.0`, and no extension or capability section
  (DEMO-11).
- `PACKAGE_BYTES` embeds `components/demo.package`, the canonical package
  bytes of PP-32 that `lattice-app-package-build` builds from
  `manifest.toml` and both components (PP-35). `CANONICAL_PACKAGE_ID`
  embeds `components/demo.package.id`, its PP-33 identifier.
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
`components/SOURCE_HASH`, a BLAKE3 hash over three parts:

1. Every guest-side file under the demo `common`, `runner`, and `viewer`
   crates, `lattice-sync-state`, the encoder fixture, `rust-toolchain.toml`,
   `.cargo/config.toml` when present, and the frozen baseline file
   `crates/app-sdk/guest/FROZEN_1_0_CONTRACTS.md`. Each file contributes its
   repo-relative path, a NUL byte, its length as u64 little-endian, and its
   bytes, in sorted path order. The frozen contract sources are excluded: the
   append-only `crates/app-sdk/view-tree` and `crates/app-sdk/input-events`
   crates, the guest SDK source directory `crates/app-sdk/guest`, and the WIT
   snapshot directory `crates/app-sdk/wasm-runtime/wit`. Additive 1.1 guest
   SDK or WIT changes must not invalidate the frozen 1.0 package hashes.
2. A canonical extraction of guest-build-relevant root workspace
   configuration: `[workspace] resolver` when present, `[workspace.package]`
   `edition` and `rust-version`, and every `[profile*]`/`[workspace.lints*]`
   entry when present. The raw root `Cargo.toml` is not hashed, so unrelated
   workspace members, workspace dependencies, and workspace metadata changes
   do not alter the hash.
3. The bytes `lock` and NUL, then one sorted line per package in the
   guests' non-dev `wasm32-unknown-unknown` dependency closure:
   `name@version source features=[...]`, with `path` as the source of path
   packages and sorted resolved features including features inherited through
   workspace dependency declarations. Guest dependency version, source, or
   feature changes still change this closure.

Only that closure of `Cargo.lock` and the extracted workspace configuration
are hashed, so unrelated lockfile and workspace changes need no regen.

The `source_hash` test recomputes that hash offline and fails when guest-side
sources drift from the frozen 1.0 components. The frozen contract crates,
guest SDK source, and WIT snapshot are excluded because additive 1.1 changes
must not invalidate the frozen 1.0 package hashes; their v0 behavior stays
covered by contract golden tests, the explicit
`FROZEN_1_0_CONTRACTS.md` baseline, and
`crates/hosts/app-runtime/tests/frozen_packages.rs` executes the committed
components to prove they still load, render vocabulary-0 trees, and handle v0
input under the current contracts. Other tests check the component preamble
and a size bound; no test rebuilds the components. Do not regenerate the
frozen 1.0 components for append-only contract changes; a changed component
needs a new package version and identifier (PP-3, PP-4).

Last, the script runs the `package_artifact` test in write mode. It builds
the package from `manifest.toml` and the committed components, then writes
`components/demo.package` and `components/demo.package.id`. Without write
mode the same test rebuilds the package, requires identical bytes and id,
and checks that `Package::decode_verified` accepts the committed bytes. It
fails with `run crates/apps/demo/package/regen.sh` when the manifest or a
component changes without a regen.
