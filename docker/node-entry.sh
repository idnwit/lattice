#!/bin/sh
# Node service entry (docs/architecture/17-dev-compose.md).
#
#   lattice-node-entry [--xvfb] <command> [<arg>...]
#
# --xvfb starts Xvfb on display :99 first (DC-15, DC-25). The command then
# starts only once config.toml in $LATTICE_DATA_DIR pins a peer (DC-22), so
# `docker compose exec` pairing reaches a running container (DC-11).
set -eu

XVFB_START_TRIES=50

if [ "${1:-}" = "--xvfb" ]; then
    shift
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
fi

config="${LATTICE_DATA_DIR:?LATTICE_DATA_DIR is required}/config.toml"
announced=""
until [ -f "$config" ] && grep -q '^\[\[peers\]\]' "$config"; do
    if [ -z "$announced" ]; then
        echo "lattice-node-entry: waiting for a pinned peer in $config" >&2
        announced=1
    fi
    sleep 1
done

echo "lattice-node-entry: starting $1" >&2
exec "$@"
