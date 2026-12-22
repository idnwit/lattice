#!/bin/sh
# Regenerates the checked-in fixture components in bin/.
# Requires: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")"

cargo gc build --release --manifest-path componentize/Cargo.toml
ENCODER="$PWD/componentize/target/release/fixture-componentize"

for guest in runner viewer imported missing-state mistyped-state mistyped-viewer mistyped-action mistyped-intent additive-viewer additive-viewer-1-0 capability-runner shell-trap-runner v1-1-wasi-viewer v1-1-unknown-viewer v1-1-mistyped-viewer v1-2-viewer fs-runner fs-viewer-import fs-mistyped-runner fs-process-runner async-runner async-process-runner async-recovery-fail-runner v1-3-viewer v1-3-wasi-runner; do
    (
        cd "guests/$guest"
        cargo gc build --release --target wasm32-unknown-unknown
    )
    artifact="$(echo "$guest" | tr - _)"
    "$ENCODER" \
        "guests/$guest/target/wasm32-unknown-unknown/release/fixture_$artifact.wasm" \
        "bin/$guest.component.wasm"
done
