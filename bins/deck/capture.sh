#!/usr/bin/env bash
# Capture the temporary Linux deck harness under Xvfb.
# Usage: bins/deck/capture.sh [output.png]
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
OUT=${1:-"$ROOT/.generated/deck-renderer/deck.png"}
mkdir -p "$(dirname "$OUT")"

SPIKE="$ROOT/.generated/nsh-spike"
if [[ ! -d "$SPIKE" && -d "$ROOT/../../../.generated/nsh-spike" ]]; then
    # In a git worktree the spike lives in the main checkout's scratch directory.
    SPIKE="$ROOT/../../../.generated/nsh-spike"
fi
if [[ -d "$SPIKE/sysroot/pkgconfig" ]]; then
    export PKG_CONFIG_PATH="$SPIKE/sysroot/pkgconfig:/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig"
fi

XVFB=${XVFB:-}
if [[ -z "$XVFB" ]]; then
    if [[ -x "$SPIKE/debs/xvfb-root/usr/bin/Xvfb" ]]; then
        XVFB="$SPIKE/debs/xvfb-root/usr/bin/Xvfb"
    else
        XVFB=$(command -v Xvfb)
    fi
fi
command -v dbus-run-session >/dev/null
command -v xwd >/dev/null
command -v ffmpeg >/dev/null

cargo gc build -p lattice-deck --locked

DISPLAY_NUM=${DISPLAY_NUM:-93}
WIDTH=${WIDTH:-1280}
HEIGHT=${HEIGHT:-800}
READY_SECONDS=${READY_SECONDS:-4}
LOG_DIR=$(dirname "$OUT")

"$XVFB" ":$DISPLAY_NUM" -screen 0 "${WIDTH}x${HEIGHT}x24" >"$LOG_DIR/xvfb.log" 2>&1 &
XVFB_PID=$!
APP_PID=
cleanup() {
    if [[ -n "$APP_PID" ]]; then kill "$APP_PID" 2>/dev/null || true; fi
    kill "$XVFB_PID" 2>/dev/null || true
}
trap cleanup EXIT
sleep 1

DISPLAY=":$DISPLAY_NUM" dbus-run-session -- env \
    GDK_BACKEND=x11 \
    GSK_RENDERER=cairo \
    "$ROOT/target/debug/lattice-deck" --width "$WIDTH" --height "$HEIGHT" \
    >"$LOG_DIR/deck.log" 2>&1 &
APP_PID=$!
sleep "$READY_SECONDS"

if ! kill -0 "$APP_PID" 2>/dev/null; then
    cat "$LOG_DIR/deck.log" >&2
    echo "lattice-deck exited before capture" >&2
    exit 1
fi

DISPLAY=":$DISPLAY_NUM" xwd -root -silent |
    ffmpeg -v error -f xwd_pipe -i - -frames:v 1 -y "$OUT"
echo "$OUT"
