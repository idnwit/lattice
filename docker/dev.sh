#!/usr/bin/env bash
# Host entry point of the compose development environment
# (docs/architecture/17-dev-compose.md).
#
#   docker/dev.sh up             build images and start relay, worker, and deck
#   docker/dev.sh pair           init configs and pin worker and deck (DC-11 to DC-14, DC-20 to DC-23)
#   docker/dev.sh smoke          fresh stack: up, pair, check start and clean stop, remove (Smoke check)
#   docker/dev.sh logs <service> print the service's persisted JSON log lines
#   docker/dev.sh down [-v]      stop and remove the stack; -v also removes the data volumes
#   docker/dev.sh compose <arg>... any other docker compose command on this stack
#
# Build the binaries on the host first (DC-29: the deck enables test-apps so the
# local Docker test setup offers dev.lattice.sample; the shipping deck build
# omits it):
#   cargo gc build --locked -p latticed -p latticed-proc -p lattice-relay -p lattice
#   cargo gc build --locked -p lattice-deck --features test-apps
#
# DC-19: every setting below is an overridable environment default.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

# Paths are made absolute: compose resolves relative ones against docker/.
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
export LATTICE_CAPTURE_DIR="$(realpath -m "${LATTICE_CAPTURE_DIR:-$root/.generated/deck-capture}")"

# Smoke check constant, in seconds.
SMOKE_START_TIMEOUT=30

DATA_DIR=/var/lib/lattice
BINARIES=(latticed latticed-proc lattice-relay lattice lattice-deck)

compose() {
    docker compose -f "$root/docker/compose.yaml" "$@"
}

# `lattice` inside one service, against its data dir (DC-11).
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
        echo "dev.sh: build on the host first (DC-5), see the header of docker/dev.sh" >&2
        exit 1
    fi
}

cmd_up() {
    require_binaries
    mkdir -p "$LATTICE_CAPTURE_DIR"
    compose up --build --detach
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
    # DC-14: the worker advertises its direct and relayed chains.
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

# Copies a service's log dir into $2, running or stopped.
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

# Succeeds when the last `<name> started` or `<name> stopped` line of log
# file $1 is `<name> $3` and carries every further JSON fragment (Smoke check).
last_lifecycle_is() {
    local file="$1" name="$2" want="$3" line last=""
    shift 3
    [ -f "$file" ] || return 1
    while IFS= read -r line; do
        case "$line" in
            *"\"$name started\""* | *"\"$name stopped\""*) last="$line" ;;
        esac
    done <"$file"
    [[ "$last" == *"\"$name $want\""* ]] || return 1
    local fragment
    for fragment in "$@"; do
        [[ "$last" == *"$fragment"* ]] || return 1
    done
}

exit_code() {
    local id
    id="$(compose ps --all --quiet "$1")" && [ -n "$id" ] \
        && docker inspect --format '{{.State.ExitCode}}' "$id" \
        || echo "unknown"
}

smoke_fail() {
    echo "smoke: FAIL: $1" >&2
    compose ps --all >&2 || true
    compose logs --no-color >&2 || true
    exit 1
}

cmd_smoke() {
    local deadline code service
    scratch="$(mktemp -d)"
    # Smoke step 6 also runs on failure.
    trap 'compose down --volumes --remove-orphans >/dev/null 2>&1 || true; rm -rf "$scratch"' EXIT

    # Step 1: a fresh stack.
    compose down --volumes --remove-orphans >/dev/null 2>&1 || true
    cmd_up
    # Step 2.
    cmd_pair

    # Step 3.
    deadline=$((SECONDS + SMOKE_START_TIMEOUT))
    # DC-28: the worker's start line shows its relay endpoint.
    until last_lifecycle_is "$scratch/relay/lattice-relay.jsonl" relay started \
        && last_lifecycle_is "$scratch/worker/latticed.jsonl" latticed started '"relay":true'; do
        if [ "$SECONDS" -ge "$deadline" ]; then
            smoke_fail "no start lines within ${SMOKE_START_TIMEOUT}s"
        fi
        sleep 1
        copy_logs relay "$scratch/relay" 2>/dev/null || true
        copy_logs worker "$scratch/worker" 2>/dev/null || true
    done
    echo "smoke: relay and worker started; the worker has a relay configured"

    # Step 4.
    compose stop
    for service in relay worker; do
        code="$(exit_code "$service")"
        [ "$code" = 0 ] || smoke_fail "$service exited with status $code"
    done
    echo "smoke: relay and worker stopped with status 0; deck status $(exit_code deck) (not gated, DC-24)"

    # Step 5: the logs persisted on the stopped services' volumes.
    copy_logs relay "$scratch/relay" || smoke_fail "cannot copy the relay log"
    copy_logs worker "$scratch/worker" || smoke_fail "cannot copy the worker log"
    last_lifecycle_is "$scratch/relay/lattice-relay.jsonl" relay stopped \
        || smoke_fail "relay log does not end with relay stopped"
    last_lifecycle_is "$scratch/worker/latticed.jsonl" latticed stopped \
        || smoke_fail "worker log does not end with latticed stopped"
    echo "smoke: stop lines persisted"
    echo "smoke: PASS"
}

case "${1:-}" in
    up) cmd_up ;;
    pair) cmd_pair ;;
    smoke) cmd_smoke ;;
    logs) shift; cmd_logs "$@" ;;
    down) shift; compose down "$@" ;;
    compose) shift; compose "$@" ;;
    *) sed -n '2,14p' "$0" >&2; exit 2 ;;
esac
