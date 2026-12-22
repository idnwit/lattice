#!/bin/sh
# Regenerates the committed echo-viewer test component.
# Requires the pinned toolchain with the wasm32-unknown-unknown target.
set -eu
cd "$(dirname "$0")"
FIXTURES="$PWD"
ROOT="$(cd ../../../.. && pwd)"
WORK="$ROOT/.generated/deck-session-fixtures"

# Reuse the wasm-engine fixture encoder: wit-component =0.262.0, own lockfile.
cargo gc build --release --locked \
    --manifest-path "$ROOT/crates/hosts/wasm-engine/fixtures/componentize/Cargo.toml" \
    --target-dir "$WORK/componentize"
ENCODER="$WORK/componentize/release/fixture-componentize"

# Remap host paths so panic locations do not embed this machine's layout.
RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$ROOT=/lattice" \
    cargo gc build --release --locked --target wasm32-unknown-unknown \
    --manifest-path "$FIXTURES/echo-viewer/Cargo.toml" \
    --target-dir "$WORK/guests"

"$ENCODER" \
    "$WORK/guests/wasm32-unknown-unknown/release/fixture_echo_viewer.wasm" \
    "$FIXTURES/echo-viewer.component.wasm"
