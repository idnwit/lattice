#!/bin/sh
# Regenerates the checked-in fixture components in bin/.
# Requires: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")"

cargo build --release --manifest-path componentize/Cargo.toml
ENCODER="$PWD/componentize/target/release/fixture-componentize"

for guest in runner viewer imported missing-state mistyped-state mistyped-viewer mistyped-action mistyped-intent additive-viewer; do
    (
        cd "guests/$guest"
        cargo build --release --target wasm32-unknown-unknown
    )
    artifact="$(echo "$guest" | tr - _)"
    "$ENCODER" \
        "guests/$guest/target/wasm32-unknown-unknown/release/fixture_$artifact.wasm" \
        "bin/$guest.component.wasm"
done
