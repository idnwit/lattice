# Frozen 1.0 contract baseline

The committed demo and sample `lattice:app@1.0.0` components were built from
`lattice-app-guest` against the frozen v0 view-tree and input-event contracts.
Their contract crates (`crates/app-sdk/view-tree` and
`crates/app-sdk/input-events`) grow append-only for vocabulary v1, so their
mutable source is excluded from the demo and sample 1.0 `SOURCE_HASH` drift
tests. This baseline file is hashed instead.

Frozen v0 surface:

- `view-tree`: `Widget` tags `0 = column`, `1 = row`, `2 = text`, `3 = button`,
  `4 = input`; `Tone` tags `0 = default`, `1 = muted`; `ViewTree {
  vocabulary_version = 0, nodes }`.
- `input-events`: `InputEvent` tags `0 = press`, `1 = submit`, `2 = key`,
  `3 = resize`; `KeyName` tags `0..=13` with `13 = character(string)`.
- Golden v0 record bytes: minimal tree `[0, 1, 1, 114, 0, 0, 0, 0]`; press
  event `[1, 97, 0]`; resize event `[1, 97, 3, 80, 24]`.

The current contract crates keep those tags and golden bytes unchanged in
their own tests. `crates/hosts/app-runtime/tests/frozen_packages.rs` executes
the committed components under the current contracts and verifies they load,
render vocabulary-0 trees, and handle v0 input.

The 1.0 guest SDK contract surface (`crates/app-sdk/guest`) and the 1.0 WIT
world snapshot (`crates/app-sdk/wasm-runtime/wit`) are frozen too. Their
committed demo and sample components were built against the 1.0 SDK exports and
`lattice:app@1.0.0` world. Additive 1.1 guest SDK and WIT source changes are not
part of the frozen 1.0 package hash and must not invalidate it. The baseline is
tracked explicitly by hashing this file, the contract crates keep their v0
golden tests, and `crates/hosts/app-runtime/tests/frozen_packages.rs` executes
the committed components to prove their 1.0 v0 behavior under current
contracts.

The demo and sample `SOURCE_HASH` drift checks also hash guest-side sources
plus a canonical extraction of guest-build-relevant workspace configuration
(`[workspace] resolver`, `[workspace.package]` edition and rust-version,
`[profile*]`, and `[workspace.lints*]`). They do not hash the raw root
`Cargo.toml`, so adding unrelated workspace members or workspace dependencies
never invalidates the frozen 1.0 baseline; guest dependency version, source,
and resolved feature changes still appear in the locked dependency closure.
