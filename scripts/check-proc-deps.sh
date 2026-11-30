#!/usr/bin/env bash
# Check the frozen daemon's edges (.rules/architecture.md › Forbidden edges):
# - latticed-proc's non-dev dependencies are a subset of {lattice-proc-ipc, rustix};
# - lattice-proc-ipc has no non-dev dependency;
# - the dev-dependencies of both are a subset of {proptest}.
# brickie's rule `latticed-proc -> hosts` cannot name a child, and deny.toml skips dev-deps:
# this script is what keeps the daemon on proc IPC v1 only.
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

for p in latticed-proc lattice-proc-ipc; do
  if ! jq -e --arg p "$p" 'any(.packages[]; .name == $p)' <<<"$meta" >/dev/null; then
    echo "::error::package $p not found in the workspace"
    exit 1
  fi
done

extra=$(deps_of latticed-proc prod | grep -v -x -e lattice-proc-ipc -e rustix || true)
[[ -z "$extra" ]] || fail "latticed-proc may depend only on lattice-proc-ipc and rustix; also has: ${extra//$'\n'/ }"

ipc=$(deps_of lattice-proc-ipc prod)
[[ -z "$ipc" ]] || fail "lattice-proc-ipc must have no dependencies; has: ${ipc//$'\n'/ }"

for p in latticed-proc lattice-proc-ipc; do
  dev=$(deps_of "$p" dev | grep -v -x -e proptest || true)
  [[ -z "$dev" ]] || fail "$p may have only proptest as a dev-dependency; also has: ${dev//$'\n'/ }"
done

if [[ $status -eq 0 ]]; then
  echo "ok: latticed-proc -> {$(deps_of latticed-proc prod | paste -sd, -)}; lattice-proc-ipc -> {}; dev -> {proptest}"
fi
exit $status
