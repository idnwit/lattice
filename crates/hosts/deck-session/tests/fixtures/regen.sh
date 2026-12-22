#!/bin/sh
# Regenerates the checked-in test-only fixture components in bin/.
# Requires the pinned toolchain from rust-toolchain.toml with the
# wasm32-unknown-unknown target: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")"
FIXTURES="$PWD"
ROOT="$(cd ../../../../.. && pwd)"
WORK="$ROOT/.generated/deck-session-fixtures"

# Reuse the wasm-engine fixture encoder: wit-component =0.262.0, own lockfile.
cargo gc build --release --locked \
    --manifest-path "$ROOT/crates/hosts/wasm-engine/fixtures/componentize/Cargo.toml" \
    --target-dir "$WORK/componentize"
ENCODER="$WORK/componentize/release/fixture-componentize"

for guest in render-trap-viewer load-trap-viewer; do
    # Remap host paths so panic locations do not embed this machine's layout.
    (
        cd "guests/$guest"
        CARGO_TARGET_DIR="$WORK/guests" \
        RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup --remap-path-prefix=$ROOT=/lattice" \
            cargo gc build --release --locked --target wasm32-unknown-unknown
    )
    artifact="$(echo "$guest" | tr - _)"
    "$ENCODER" \
        "$WORK/guests/wasm32-unknown-unknown/release/fixture_$artifact.wasm" \
        "$FIXTURES/bin/$guest.component.wasm"
done
