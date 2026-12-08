#!/usr/bin/env bash
# Check the frozen daemon's edges (.rules/architecture.md › Forbidden edges):
# - latticed-proc's non-dev dependencies are a subset of
#   {lattice-proc-ipc, lattice-proc-state, rustix};
# - lattice-proc-wire has no non-dev dependency;
# - lattice-proc-ipc's non-dev dependencies are a subset of {lattice-proc-wire};
# - lattice-proc-state's non-dev dependencies are a subset of {rustix};
# - the dev-dependencies of all four are a subset of {proptest}.
# brickie's rule `latticed-proc -> hosts` cannot name a child, and deny.toml skips dev-deps:
# this script is what keeps the daemon on proc IPC v1 and its regions only.
#
#   scripts/check-proc-deps.sh [path/to/cargo-metadata.json]
#
# Used by CI (.github/workflows/ci.yml, job proc-deps). Needs cargo and jq. The optional
# argument reads metadata from a file instead of running cargo (for testing the check).
set -euo pipefail

if [[ $# -ge 1 ]]; then
  meta=$(cat "$1")
else
  meta=$(cargo metadata --format-version 1 --no-deps --locked)
fi

deps_of() { # $1 = package, $2 = "dev" or "prod"; prints dependency names, one per line
  jq -r --arg p "$1" --arg k "$2" \
    '.packages[] | select(.name == $p) | .dependencies[]
     | select(if $k == "dev" then .kind == "dev" else .kind != "dev" end) | .name' \
    <<<"$meta" | sort -u
}

status=0
fail() { echo "::error::$1"; status=1; }

for p in latticed-proc lattice-proc-wire lattice-proc-ipc lattice-proc-state; do
  if ! jq -e --arg p "$p" 'any(.packages[]; .name == $p)' <<<"$meta" >/dev/null; then
    echo "::error::package $p not found in the workspace"
    exit 1
  fi
done

extra=$(deps_of latticed-proc prod | grep -v -x -e lattice-proc-ipc -e lattice-proc-state -e rustix || true)
[[ -z "$extra" ]] || fail "latticed-proc may depend only on lattice-proc-ipc, lattice-proc-state and rustix; also has: ${extra//$'\n'/ }"

wire=$(deps_of lattice-proc-wire prod)
[[ -z "$wire" ]] || fail "lattice-proc-wire must have no dependencies; has: ${wire//$'\n'/ }"

ipc=$(deps_of lattice-proc-ipc prod | grep -v -x -e lattice-proc-wire || true)
[[ -z "$ipc" ]] || fail "lattice-proc-ipc may depend only on lattice-proc-wire; also has: ${ipc//$'\n'/ }"

state=$(deps_of lattice-proc-state prod | grep -v -x -e rustix || true)
[[ -z "$state" ]] || fail "lattice-proc-state may depend only on rustix; also has: ${state//$'\n'/ }"

for p in latticed-proc lattice-proc-wire lattice-proc-ipc lattice-proc-state; do
  dev=$(deps_of "$p" dev | grep -v -x -e proptest || true)
  [[ -z "$dev" ]] || fail "$p may have only proptest as a dev-dependency; also has: ${dev//$'\n'/ }"
done

if [[ $status -eq 0 ]]; then
  echo "ok: latticed-proc -> {$(deps_of latticed-proc prod | paste -sd, -)}; lattice-proc-wire -> {}; lattice-proc-ipc -> {$(deps_of lattice-proc-ipc prod | paste -sd, -)}; lattice-proc-state -> {$(deps_of lattice-proc-state prod | paste -sd, -)}; dev -> {proptest}"
fi
exit $status
