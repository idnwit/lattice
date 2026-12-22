#!/bin/sh
# Regenerates the committed sample components in components/.
# Requires the pinned toolchain from rust-toolchain.toml with the
# wasm32-unknown-unknown target: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")"
PACKAGE_DIR="$PWD"
ROOT="$(cd ../../../.. && pwd)"
WORK="$ROOT/.generated/sample-package"

# Reuse the wasm-engine fixture encoder: wit-component =0.262.0, own lockfile.
cargo gc build --release --locked \
    --manifest-path "$ROOT/crates/hosts/wasm-engine/fixtures/componentize/Cargo.toml" \
    --target-dir "$WORK/componentize"
ENCODER="$WORK/componentize/release/fixture-componentize"

# Remap host paths so panic locations do not embed this machine's layout.
cd "$ROOT"
CARGO_TARGET_DIR="$WORK/guests" \
RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$ROOT=/lattice" \
    cargo gc build --release --locked --target wasm32-unknown-unknown \
    -p lattice-sample-runner -p lattice-sample-viewer

for world in runner viewer; do
    "$ENCODER" \
        "$WORK/guests/wasm32-unknown-unknown/release/lattice_sample_$world.wasm" \
        "$PACKAGE_DIR/components/$world.component.wasm"
done

# Record the source hash the drift test (tests/source_hash.rs) checks.
LATTICE_SAMPLE_WRITE_SOURCE_HASH=1 \
    cargo gc test --locked -p lattice-sample-package --test source_hash

# Convert manifest.toml plus the components into the canonical package and
# its identifier, which the drift test (tests/package_artifact.rs) checks.
LATTICE_SAMPLE_WRITE_PACKAGE=1 \
    cargo gc test --locked -p lattice-sample-package --test package_artifact
