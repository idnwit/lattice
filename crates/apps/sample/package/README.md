# lattice-sample-package

Test-only `dev.lattice.sample` package of ROADMAP R5.8: the authored
`manifest.toml`, the committed runner and viewer components, the canonical
package built from them, and the names its guests use. The opt-in
`test-apps` feature of `lattice-deck` (local Docker test setup) and tests
depend on it; the default shipping deck feature graph never reaches it. The
crate exposes plain bytes and names, so it depends on nothing.

## Usage

```rust
use lattice_sample_package::{
    APP_ID, CANONICAL_PACKAGE_ID, KEY_BUMP, PACKAGE_BYTES, RUNNER_COMPONENT, SCHEMA_VERSION,
    VIEWER_COMPONENT,
};

assert_eq!(APP_ID, "dev.lattice.sample");
assert_eq!(SCHEMA_VERSION, 1);
assert_eq!(CANONICAL_PACKAGE_ID.len(), 64);
assert_eq!(KEY_BUMP, "sample.bump");
assert!(PACKAGE_BYTES.len() > RUNNER_COMPONENT.len() + VIEWER_COMPONENT.len());
```

## Design

- `manifest.toml`: pane mode, a WASM runner, `api` `lattice:app@1.0.0`, and
  no extension or capability section.
- `lattice-sample-runner` and `lattice-sample-viewer` depend only on
  `lattice-app-guest`. Their READMEs own the state, intents, and tree.
- The state family registers no validator (SP-118): hosts pass an empty
  registry at `SCHEMA_VERSION`.
- The `ACTION_*` and `KEY_*` constants mirror the guest sources; the
  end-to-end tests that use them fail when the two drift.

## Tests

| Test | Proves |
|---|---|
| `dependencies` | The guests depend directly on the SDK only; their `wasm32` closure stays inside the SDK; the default `lattice-deck` feature graph never reaches the sample |
| `capabilities` | The manifest builds, and adding any MF-15 section refuses it |
| `package_artifact` | The committed package matches a rebuild and verifies |
| `source_hash` | The frozen 1.0 components match their recorded guest-side sources and baseline (contract crates excluded) |

## Regeneration

```sh
rustup target add wasm32-unknown-unknown
crates/apps/sample/package/regen.sh
```

The script mirrors `crates/apps/demo/package/regen.sh`: the same pinned
toolchain, path remapping, encoder, source hash, and package write mode,
with scratch output in `.generated/sample-package/`. The source hash covers
the sample `runner` and `viewer` crates, `lattice-sync-state`, the encoder,
`rust-toolchain.toml`, `.cargo/config.toml` when present, the frozen baseline
file `crates/app-sdk/guest/FROZEN_1_0_CONTRACTS.md`, a canonical extraction of
guest-build-relevant workspace configuration (`[workspace] resolver`,
`[workspace.package]` edition and rust-version, `[profile*]`, and
`[workspace.lints*]`), and the guests' locked dependency closure (version,
source, and sorted resolved features). It excludes
raw root `Cargo.toml` members and workspace dependencies, the append-only
contract crates `crates/app-sdk/view-tree` and `crates/app-sdk/input-events`,
the guest SDK source directory `crates/app-sdk/guest`, and the WIT snapshot
directory `crates/app-sdk/wasm-runtime/wit`, whose 1.0 contracts are frozen.
Additive 1.1 guest SDK or WIT changes must not invalidate the frozen 1.0
package hashes. `crates/hosts/app-runtime/tests/frozen_packages.rs` executes
the committed components to verify v0 behavior under the current contracts.
Do not regenerate frozen 1.0 components for append-only contract changes or
unrelated workspace evolution.
