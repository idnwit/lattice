#!/usr/bin/env bash
# General two-relay / two-worker / two-deck compose e2e check.
#
#   LATTICE_TARGET_DIR=target docker/e2e-multi.sh
#
# Topology: relay1+worker1+deck1 on relay1, relay2+worker2+deck2 on relay2.
# Workers advertise only their relayed chain, so each deck must reach its
# worker through its relay. The script checks relay/worker/deck logs for
# handshakes and bound worker sessions, stops the stack cleanly, and removes
# the stack and its volumes (unless E2E_KEEP=1).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
export LATTICE_TARGET_DIR="$(realpath -m "${LATTICE_TARGET_DIR:-${CARGO_TARGET_DIR:-$root/target}}")"
export LATTICE_PROFILE="${LATTICE_PROFILE:-debug}"
export LATTICE_BASE_IMAGE="${LATTICE_BASE_IMAGE:-ubuntu:24.04}"
export LATTICE_SUBNET="${LATTICE_SUBNET:-10.87.0.0/24}"
export RELAY_PORT="${RELAY_PORT:-7000}"
export WORKER_PORT="${WORKER_PORT:-7100}"
export RELAY1_IP="${RELAY1_IP:-10.87.0.11}"
export RELAY2_IP="${RELAY2_IP:-10.87.0.12}"
export WORKER1_IP="${WORKER1_IP:-10.87.0.21}"
export WORKER2_IP="${WORKER2_IP:-10.87.0.22}"
export DECK1_IP="${DECK1_IP:-10.87.0.31}"
export DECK2_IP="${DECK2_IP:-10.87.0.32}"
export CAPTURE1_DIR="$(realpath -m "${CAPTURE1_DIR:-$root/.generated/deck-capture-d1}")"
export CAPTURE2_DIR="$(realpath -m "${CAPTURE2_DIR:-$root/.generated/deck-capture-d2}")"

DATA_DIR=/var/lib/lattice
PROJECT=lattice-multi-e2e
EVIDENCE_DIR="$root/.generated/e2e-multi"
START_TIMEOUT="${E2E_START_TIMEOUT:-90}"
BINARIES=(latticed latticed-proc lattice-relay lattice lattice-deck)

compose() {
    docker compose -p "$PROJECT" -f "$root/docker/multi-compose.yaml" "$@"
}

SCRATCH=""
cleanup() {
    if [ -n "${SCRATCH:-}" ]; then
        rm -rf "$SCRATCH"
    fi
    if [ "${E2E_KEEP:-0}" != 1 ]; then
        compose down --volumes --remove-orphans >/dev/null 2>&1 || true
    fi
}

ladder() {
    local service="$1"
    shift
    compose exec -T "$service" lattice --data-dir "$DATA_DIR" "$@"
}

require_binaries() {
    local missing=0 binary
    for binary in "${BINARIES[@]}"; do
        if [ ! -x "$LATTICE_TARGET_DIR/$LATTICE_PROFILE/$binary" ]; then
            echo "e2e-multi: missing $LATTICE_TARGET_DIR/$LATTICE_PROFILE/$binary" >&2
            missing=1
        fi
    done
    if [ "$missing" -ne 0 ]; then
        echo "e2e-multi: build host binaries first (see docker/dev.sh header)" >&2
        exit 1
    fi
}

set_relay() {
    local service="$1" relay_ip="$2"
    compose exec -T "$service" sh -eu -c '
        config="$1/config.toml"
        if grep -q "^\[relay\]" "$config"; then
            exit 0
        fi
        umask 077
        { cat "$config"; printf "\n[relay]\naddr = \"udp://%s:%s\"\n" "$2" "$3"; } > "$config.tmp"
        mv "$config.tmp" "$config"
    ' sh "$DATA_DIR" "$relay_ip" "$RELAY_PORT"
}

peer_id() {
    sed -n 's/.*"peer_id":"\([0-9a-f]*\)".*/\1/p' | head -n 1
}

pair_one() {
    local worker="$1" deck="$2" relay_ip="$3"
    local relayed="/ip4/${relay_ip}/udp/${RELAY_PORT}/relay"
    ladder "$worker" init --role worker --chain "$relayed"
    ladder "$deck" init --role deck
    set_relay "$worker" "$relay_ip"
    set_relay "$deck" "$relay_ip"
    local worker_payload deck_payload
    worker_payload="$(ladder "$worker" pair)"
    ladder "$deck" pair add "$worker_payload" >/dev/null
    deck_payload="$(ladder "$deck" pair)"
    ladder "$worker" pair add "$deck_payload" >/dev/null
    printf '%s\n' "$worker_payload" | peer_id
    printf '%s\n' "$deck_payload" | peer_id
}

copy_logs() {
    local service="$1" dest="$2" scratch="$3"
    rm -rf "$dest"
    if compose cp "$service:$DATA_DIR/logs" "$scratch" >/dev/null 2>&1; then
        mv "$scratch" "$dest"
    else
        return 1
    fi
}

fail() {
    echo "e2e-multi: FAIL: $1" >&2
    compose ps --all >&2 || true
    compose logs --no-color >&2 || true
    exit 1
}

cmd_run() {
    require_binaries
    mkdir -p "$CAPTURE1_DIR" "$CAPTURE2_DIR"
    rm -rf "$EVIDENCE_DIR"
    mkdir -p "$EVIDENCE_DIR"
    compose down --volumes --remove-orphans >/dev/null 2>&1 || true
    trap cleanup EXIT
    compose up --build --detach

    # Pair D1<->W1 through relay1, D2<->W2 through relay2.
    local w1_peer d1_peer w2_peer d2_peer pair1 pair2
    pair_one worker1 deck1 "$RELAY1_IP" > "$EVIDENCE_DIR/pair1.txt"
    pair_one worker2 deck2 "$RELAY2_IP" > "$EVIDENCE_DIR/pair2.txt"
    w1_peer="$(sed -n '1p' "$EVIDENCE_DIR/pair1.txt")"
    d1_peer="$(sed -n '2p' "$EVIDENCE_DIR/pair1.txt")"
    w2_peer="$(sed -n '1p' "$EVIDENCE_DIR/pair2.txt")"
    d2_peer="$(sed -n '2p' "$EVIDENCE_DIR/pair2.txt")"
    echo "e2e-multi: pairs deck1=$d1_peer/worker1=$w1_peer via relay1=$RELAY1_IP, deck2=$d2_peer/worker2=$w2_peer via relay2=$RELAY2_IP"
    # Restart workers first and give their relay registration a moment to
    # settle before the decks dial; container restarts are not synchronized.
    compose restart worker1 worker2 >/dev/null
    sleep 5
    compose restart deck1 deck2 >/dev/null

    local deadline
    SCRATCH="$(mktemp -d)"
    local scratch="$SCRATCH"
    deadline=$((SECONDS + START_TIMEOUT))
    local ok=0
    while [ "$SECONDS" -lt "$deadline" ]; do
        copy_logs relay1 "$EVIDENCE_DIR/relay1" "$scratch/l1" 2>/dev/null || true
        copy_logs relay2 "$EVIDENCE_DIR/relay2" "$scratch/l2" 2>/dev/null || true
        copy_logs worker1 "$EVIDENCE_DIR/worker1" "$scratch/w1" 2>/dev/null || true
        copy_logs worker2 "$EVIDENCE_DIR/worker2" "$scratch/w2" 2>/dev/null || true
        copy_logs deck1 "$EVIDENCE_DIR/deck1" "$scratch/d1" 2>/dev/null || true
        copy_logs deck2 "$EVIDENCE_DIR/deck2" "$scratch/d2" 2>/dev/null || true
        if grep -q "\"message\":\"worker session bound\".*\"peer\":\"$w1_peer\"" "$EVIDENCE_DIR/deck1/lattice-deck.jsonl" 2>/dev/null \
            && grep -q "\"message\":\"worker session bound\".*\"peer\":\"$w2_peer\"" "$EVIDENCE_DIR/deck2/lattice-deck.jsonl" 2>/dev/null \
            && grep -q "\"message\":\"deck config loaded\".*\"relay\":\"Some($RELAY1_IP:$RELAY_PORT)\"" "$EVIDENCE_DIR/deck1/lattice-deck.jsonl" 2>/dev/null \
            && grep -q "\"message\":\"deck config loaded\".*\"relay\":\"Some($RELAY2_IP:$RELAY_PORT)\"" "$EVIDENCE_DIR/deck2/lattice-deck.jsonl" 2>/dev/null \
            && grep -q "\"message\":\"deck connected\".*\"peer\":\"$d1_peer\"" "$EVIDENCE_DIR/worker1/latticed.jsonl" 2>/dev/null \
            && grep -q "\"message\":\"deck connected\".*\"peer\":\"$d2_peer\"" "$EVIDENCE_DIR/worker2/latticed.jsonl" 2>/dev/null \
            && grep -q "\"message\":\"latticed started\".*\"relay\":true" "$EVIDENCE_DIR/worker1/latticed.jsonl" 2>/dev/null \
            && grep -q "\"message\":\"latticed started\".*\"relay\":true" "$EVIDENCE_DIR/worker2/latticed.jsonl" 2>/dev/null; then
            ok=1
            break
        fi
        sleep 1
    done
    [ "$ok" = 1 ] || fail "deck/worker sessions did not bind within ${START_TIMEOUT}s"
    echo "e2e-multi: both decks bound their workers and both workers saw their deck connections"

    # Clean stop and persisted lifecycle log lines.
    compose stop >/dev/null
    local service code
    for service in relay1 relay2 worker1 worker2; do
        code="$(compose ps --all --quiet "$service" >/dev/null 2>&1 && docker inspect --format '{{.State.ExitCode}}' "$(compose ps --all --quiet "$service")" || echo unknown)"
        [ "$code" = 0 ] || fail "$service exited with status $code"
    done
    copy_logs relay1 "$EVIDENCE_DIR/relay1" "$scratch/l1" || fail "copy relay1 log"
    copy_logs relay2 "$EVIDENCE_DIR/relay2" "$scratch/l2" || fail "copy relay2 log"
    copy_logs worker1 "$EVIDENCE_DIR/worker1" "$scratch/w1" || fail "copy worker1 log"
    copy_logs worker2 "$EVIDENCE_DIR/worker2" "$scratch/w2" || fail "copy worker2 log"
    grep -q '"relay stopped"' "$EVIDENCE_DIR/relay1/lattice-relay.jsonl" || fail "relay1 stop line missing"
    grep -q '"relay stopped"' "$EVIDENCE_DIR/relay2/lattice-relay.jsonl" || fail "relay2 stop line missing"
    grep -q '"latticed stopped"' "$EVIDENCE_DIR/worker1/latticed.jsonl" || fail "worker1 stop line missing"
    grep -q '"latticed stopped"' "$EVIDENCE_DIR/worker2/latticed.jsonl" || fail "worker2 stop line missing"
    echo "e2e-multi: PASS (evidence: $EVIDENCE_DIR)"
}

cmd_run "$@"
