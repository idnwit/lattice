#!/bin/sh
# Regenerates the committed files manager components in components/.
# Requires the pinned toolchain from rust-toolchain.toml with the
# wasm32-unknown-unknown target: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")"
PACKAGE_DIR="$PWD"
ROOT="$(cd ../../../.. && pwd)"
WORK="$ROOT/.generated/files-package"

mkdir -p "$PACKAGE_DIR/components"
cargo gc build --release --locked \
    --manifest-path "$ROOT/crates/hosts/wasm-engine/fixtures/componentize/Cargo.toml" \
    --target-dir "$WORK/componentize"
ENCODER="$WORK/componentize/release/fixture-componentize"

cd "$ROOT"
CARGO_TARGET_DIR="$WORK/guests" \
RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$ROOT=/lattice" \
    cargo gc build --release --locked --target wasm32-unknown-unknown \
    -p lattice-files-runner -p lattice-files-viewer

for world in runner viewer; do
    "$ENCODER" \
        "$WORK/guests/wasm32-unknown-unknown/release/lattice_files_$world.wasm" \
        "$PACKAGE_DIR/components/$world.component.wasm"
done

LATTICE_FILES_WRITE_PACKAGE=1 \
    cargo gc test --locked -p lattice-files-package --test package_artifact
