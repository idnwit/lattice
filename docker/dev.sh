#!/usr/bin/env bash
# Compose UI lab for manual agent e2e (docs/architecture/17-dev-compose.md).
#
#   docker/dev.sh up                 build images and start relay, worker, and deck
#   docker/dev.sh lab                init unpinned deck/worker configs and start
#   docker/dev.sh focus              focus the deck window (Xvfb has no WM)
#   docker/dev.sh pair               init configs and pin worker and deck (DC-11 to DC-14, DC-20 to DC-23)
#   docker/dev.sh screenshot [name]  capture the deck Xvfb root to /capture/<name>.png
#   docker/dev.sh click <x> <y>      left-click deck screen at pixel x y
#   docker/dev.sh key <keys...>      send xdotool key sequence to the deck
#   docker/dev.sh type <text>        type text into the focused deck window
#   docker/dev.sh clipboard <text>   set the deck container clipboard
#   docker/dev.sh web                print the deck browser remote-control URL
#   docker/dev.sh logs <service>     print the service's persisted JSON log lines
#   docker/dev.sh down [-v]          stop and remove the stack; -v also removes data volumes
#   docker/dev.sh compose <arg>...   any other docker compose command on this stack
#
# Build host binaries first (DC-29: build deck with test-apps for dev.lattice.sample):
#   cargo gc build --locked -p latticed -p latticed-proc -p lattice-relay -p lattice
#   cargo gc build --locked -p lattice-deck --features test-apps
#
# DC-19: every setting below is an overridable environment default.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

export LATTICE_TARGET_DIR="$(realpath -m "${LATTICE_TARGET_DIR:-${CARGO_TARGET_DIR:-$root/target}}")"
export LATTICE_PROFILE="${LATTICE_PROFILE:-debug}"
export LATTICE_BASE_IMAGE="${LATTICE_BASE_IMAGE:-ubuntu:24.04}"
export LATTICE_SUBNET="${LATTICE_SUBNET:-10.86.0.0/24}"
export LATTICE_RELAY_IP="${LATTICE_RELAY_IP:-10.86.0.10}"
export LATTICE_RELAY_PORT="${LATTICE_RELAY_PORT:-7000}"
export LATTICE_WORKER_IP="${LATTICE_WORKER_IP:-10.86.0.20}"
export LATTICE_WORKER_PORT="${LATTICE_WORKER_PORT:-7100}"
export LATTICE_DECK_IP="${LATTICE_DECK_IP:-10.86.0.30}"
export LATTICE_DECK_ARGS="${LATTICE_DECK_ARGS:-}"
export LATTICE_WEB_BIND="${LATTICE_WEB_BIND:-127.0.0.1}"
export LATTICE_WEB_PORT="${LATTICE_WEB_PORT:-6080}"
export LATTICE_CAPTURE_DIR="$(realpath -m "${LATTICE_CAPTURE_DIR:-$root/.generated/lab/manual/ui}")"

DATA_DIR=/var/lib/lattice
BINARIES=(latticed latticed-proc lattice-relay lattice lattice-deck)

compose() {
    docker compose -f "$root/docker/compose.yaml" "$@"
}

lattice_in() {
    local service="$1"
    shift
    compose exec -T "$service" lattice --data-dir "$DATA_DIR" "$@"
}

require_binaries() {
    local missing=0 binary
    for binary in "${BINARIES[@]}"; do
        if [ ! -x "$LATTICE_TARGET_DIR/$LATTICE_PROFILE/$binary" ]; then
            echo "dev.sh: missing $LATTICE_TARGET_DIR/$LATTICE_PROFILE/$binary" >&2
            missing=1
        fi
    done
    if [ "$missing" -ne 0 ]; then
        echo "dev.sh: build on the host first (see the header of docker/dev.sh)" >&2
        exit 1
    fi
}

cmd_up() {
    require_binaries
    mkdir -p "$LATTICE_CAPTURE_DIR"
    compose up --build --detach
}

wait_exec() {
    local tries=0
    until compose exec -T "$1" true 2>/dev/null; do
        tries=$((tries + 1))
        if [ "$tries" -ge 50 ]; then
            echo "dev.sh: $1 is not running" >&2
            return 1
        fi
        sleep 0.2
    done
}

cmd_lab() {
    require_binaries
    mkdir -p "$LATTICE_CAPTURE_DIR"
    LATTICE_ALLOW_UNPINNED=1 compose up --build --detach
    wait_exec deck
    wait_exec worker
    local config="$DATA_DIR/config.toml" relayed
    relayed="/ip4/$LATTICE_RELAY_IP/udp/$LATTICE_RELAY_PORT/relay"
    if ! compose exec -T deck sh -c '[ -f "$1" ] && grep -q "^\[relay\]" "$1"' sh "$config"; then
        if ! compose exec -T deck sh -c '[ -f "$1" ]' sh "$config"; then
            lattice_in deck init --role deck
        fi
        set_relay deck
    fi
    if ! compose exec -T worker sh -c '[ -f "$1" ] && grep -q "^\[relay\]" "$1"' sh "$config"; then
        if ! compose exec -T worker sh -c '[ -f "$1" ]' sh "$config"; then
            lattice_in worker init --role worker \
                --chain "/ip4/$LATTICE_WORKER_IP/udp/$LATTICE_WORKER_PORT" \
                --chain "$relayed"
        fi
        set_relay worker
    fi
}

# DC-20, DC-21: append `[relay] addr` once, replacing config.toml by rename.
set_relay() {
    compose exec -T "$1" sh -eu -c '
        config="$1/config.toml"
        if grep -q "^\[relay\]" "$config"; then
            exit 0
        fi
        umask 077
        { cat "$config"; printf "\n[relay]\naddr = \"udp://%s\"\n" "$2"; } > "$config.tmp"
        mv "$config.tmp" "$config"
    ' sh "$DATA_DIR" "$LATTICE_RELAY_IP:$LATTICE_RELAY_PORT"
}

cmd_pair() {
    local direct="/ip4/$LATTICE_WORKER_IP/udp/$LATTICE_WORKER_PORT"
    local relayed="/ip4/$LATTICE_RELAY_IP/udp/$LATTICE_RELAY_PORT/relay"
    local worker_payload deck_payload
    lattice_in worker init --role worker --chain "$direct" --chain "$relayed"
    lattice_in deck init --role deck
    set_relay worker
    set_relay deck
    worker_payload="$(lattice_in worker pair)"
    lattice_in deck pair add "$worker_payload"
    deck_payload="$(lattice_in deck pair)"
    lattice_in worker pair add "$deck_payload"
    # DC-12: pins apply only at the next node start (PAIR-30).
    compose restart worker deck
}

copy_logs() {
    rm -rf "$2"
    compose cp "$1:$DATA_DIR/logs" "$2" >/dev/null 2>&1
}

cmd_logs() {
    local service="${1:?usage: dev.sh logs <service>}" scratch status=0
    scratch="$(mktemp -d)"
    if copy_logs "$service" "$scratch/logs"; then
        cat "$scratch"/logs/*.jsonl || status=$?
    else
        echo "dev.sh: $service has no $DATA_DIR/logs" >&2
        status=1
    fi
    rm -rf "$scratch"
    return "$status"
}

cmd_focus() {
    # Xvfb runs without a window manager, so focus the deck window explicitly.
    local wid
    wid="$(compose exec -T deck sh -c 'pid=$(pgrep -x lattice-deck | head -n 1); [ -n "$pid" ] && DISPLAY=:99 xdotool search --onlyvisible --pid "$pid" | head -n 1')" || true
    if [ -z "$wid" ]; then
        echo "dev.sh: deck window not found (is the deck running?)" >&2
        return 1
    fi
    compose exec -T deck env DISPLAY=:99 xdotool windowfocus "$wid"
}

cmd_screenshot() {
    local name="${1:-screen}"
    case "$name" in
        */*|*..*|"") echo "usage: dev.sh screenshot <name>" >&2; exit 2 ;;
    esac
    mkdir -p "$LATTICE_CAPTURE_DIR"
    compose exec -T deck sh -c 'DISPLAY=:99 scrot -o "/capture/$1.png"' sh "$name"
    local host_dir
    host_dir="$(docker inspect --format '{{range .Mounts}}{{if eq .Destination "/capture"}}{{.Source}}{{end}}{{end}}' "$(compose ps -q deck)")"
    echo "${host_dir:-$LATTICE_CAPTURE_DIR}/$name.png"
}

cmd_click() {
    local x="${1:?usage: dev.sh click <x> <y>}" y="${2:?usage: dev.sh click <x> <y>}"
    compose exec -T deck sh -c 'DISPLAY=:99 xdotool mousemove "$1" "$2" click 1' sh "$x" "$y"
}

cmd_key() {
    [ "$#" -gt 0 ] || { echo "usage: dev.sh key <keys...>" >&2; exit 2; }
    cmd_focus
    compose exec -T deck sh -c 'DISPLAY=:99 xdotool key "$@"' sh "$@"
}

cmd_type() {
    local text="${1:?usage: dev.sh type <text>}"
    cmd_focus
    compose exec -T deck sh -c 'DISPLAY=:99 xdotool type --clearmodifiers --delay 20 -- "$1"' sh "$text"
}

cmd_clipboard() {
    local text="${1:-}"
    printf '%s' "$text" | compose exec -T deck sh -c 'DISPLAY=:99 xclip -selection clipboard'
}

cmd_web() {
    local host="$LATTICE_WEB_BIND"
    case "$host" in
        0.0.0.0|::) host=127.0.0.1 ;;
    esac
    echo "http://${host}:${LATTICE_WEB_PORT}/vnc.html?autoconnect=true&resize=scale"
}

case "${1:-}" in
    up) cmd_up ;;
    lab) cmd_lab ;;
    focus) cmd_focus ;;
    pair) cmd_pair ;;
    screenshot) shift; cmd_screenshot "$@" ;;
    click) shift; cmd_click "$@" ;;
    key) shift; cmd_key "$@" ;;
    type) shift; cmd_type "$@" ;;
    clipboard) shift; cmd_clipboard "$@" ;;
    web) cmd_web ;;
    logs) shift; cmd_logs "$@" ;;
    down) shift; compose down "$@" ;;
    compose) shift; compose "$@" ;;
    *) sed -n '2,19p' "$0" >&2; exit 2 ;;
esac
