#!/bin/sh
# Node service entry (docs/architecture/17-dev-compose.md).
#
#   lattice-node-entry [--xvfb] [--web] [--proc] <command> [<arg>...]
#
# --xvfb starts Xvfb on display :99 first (DC-15, DC-25). --web starts x11vnc
# on 127.0.0.1:5900 and a noVNC websocket proxy on 0.0.0.0:6080 after Xvfb
# (DC-31); it requires --xvfb. --proc starts
# `latticed-proc serve` first and waits for its socket (LP-43). The command
# then starts only once config.toml in $LATTICE_DATA_DIR pins a peer (DC-22),
# so `docker compose exec` pairing reaches a running container (DC-11).
# LATTICE_ALLOW_UNPINNED=1 starts once config.toml exists, for a worker with [relay], for
# the manual UI lab's first-run Add worker screen (DC-25).
set -eu

XVFB_START_TRIES=50
PROC_START_TRIES=50
start_proc=0
start_xvfb=0
start_web=0

while [ $# -gt 0 ]; do
    case "$1" in
        --xvfb)
            shift
            start_xvfb=1
            Xvfb :99 -screen 0 1280x800x24 -nolisten tcp &
            xvfb=$!
            tries=0
            while [ ! -S /tmp/.X11-unix/X99 ]; do
                # Xvfb gets XVFB_START_TRIES x 0.2 s to open its socket.
                if ! kill -0 "$xvfb" 2>/dev/null || [ "$tries" -ge "$XVFB_START_TRIES" ]; then
                    echo "lattice-node-entry: Xvfb did not start" >&2
                    exit 1
                fi
                tries=$((tries + 1))
                sleep 0.2
            done
            echo "lattice-node-entry: Xvfb ready on :99" >&2
            ;;
        --web)
            start_web=1
            shift
            ;;
        --proc)
            start_proc=1
            shift
            ;;
        *)
            break
            ;;
    esac
done

if [ "$start_web" -eq 1 ]; then
    if [ "$start_xvfb" -ne 1 ]; then
        echo "lattice-node-entry: --web requires --xvfb" >&2
        exit 1
    fi
    # DC-31: x11vnc stays loopback-only inside the container; noVNC serves
    # the browser UI on the published container port.
    x11vnc -display :99 -forever -shared -localhost -nopw -quiet -rfbport 5900 &
    websockify --web=/usr/share/novnc 0.0.0.0:6080 127.0.0.1:5900 &
    echo "lattice-node-entry: web remote control ready on :6080" >&2
fi

config="${LATTICE_DATA_DIR:?LATTICE_DATA_DIR is required}/config.toml"
announced=""
if [ "${LATTICE_ALLOW_UNPINNED:-0}" = 1 ]; then
    until [ -f "$config" ] && grep -Eq '^role = "deck"|^\[relay\]' "$config"; do
        if [ -z "$announced" ]; then
            echo "lattice-node-entry: waiting for $config (unpinned lab mode)" >&2
            announced=1
        fi
        sleep 1
    done
else
    until [ -f "$config" ] && grep -q '^\[\[peers\]\]' "$config"; do
        if [ -z "$announced" ]; then
            echo "lattice-node-entry: waiting for a pinned peer in $config" >&2
            announced=1
        fi
        sleep 1
    done
fi

if [ "$start_proc" -eq 1 ]; then
    case "${XDG_RUNTIME_DIR:-}" in
        /*) proc_socket="$XDG_RUNTIME_DIR/lattice/proc.sock" ;;
        *) proc_socket="$LATTICE_DATA_DIR/run/proc.sock" ;;
    esac
    # A socket file on disk without a live bound socket in /proc/net/unix is
    # stale from an earlier container run; remove it before launching (LP-12).
    if [ -S "$proc_socket" ] && ! grep -Fq " $proc_socket" /proc/net/unix 2>/dev/null; then
        rm -f "$proc_socket"
    fi
    latticed-proc --data-dir "${LATTICE_DATA_DIR:?LATTICE_DATA_DIR is required}" serve &
    proc_pid=$!
    tries=0
    while :; do
        if ! kill -0 "$proc_pid" 2>/dev/null; then
            echo "lattice-node-entry: latticed-proc exited during startup" >&2
            exit 1
        fi
        if [ -S "$proc_socket" ] && grep -Fq " $proc_socket" /proc/net/unix 2>/dev/null; then
            break
        fi
        if [ "$tries" -ge "$PROC_START_TRIES" ]; then
            echo "lattice-node-entry: latticed-proc did not start" >&2
            exit 1
        fi
        tries=$((tries + 1))
        sleep 0.2
    done
    echo "lattice-node-entry: latticed-proc ready on $proc_socket" >&2
fi

echo "lattice-node-entry: starting $1" >&2
exec "$@"
