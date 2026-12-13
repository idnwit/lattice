#!/usr/bin/env bash
# Capture proof screenshots of the GPUI deck with the real WASM demo.
# Renders offscreen through the wgpu headless renderer; needs a Vulkan
# driver (Mesa lavapipe works) and no display server.
# Usage: bins/deck/capture.sh [output-dir]
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
OUT=${1:-"$ROOT/.generated/deck-capture"}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)

cd "$ROOT"
LATTICE_DECK_CAPTURE="$OUT" cargo gc test -p lattice-deck --locked -- --ignored headless_capture
ls "$OUT"/*.png
