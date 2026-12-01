#!/usr/bin/env bash
# Check that a change to the frozen daemon bumps its own version
# (docs/architecture/14-proc-state.md, rule 21):
# if HEAD differs from its merge base with BASE in any file under bins/latticed-proc/,
# crates/hosts/proc-ipc/ or crates/hosts/proc-state/ other than *.md, then the
# latticed-proc version at HEAD must be greater than at the merge base.
# An install with an unchanged version never upgrades the running daemon (rule 12), so a
# change without a bump would never reach a running worker.
#
#   scripts/check-proc-version.sh [BASE]
#
# BASE defaults to origin/$GITHUB_BASE_REF, else origin/main. Used by CI
# (.github/workflows/ci.yml, job proc-version; needs full history). Tests:
# scripts/check-proc-version-test.sh. Needs git and awk.
set -euo pipefail

base="${1:-origin/${GITHUB_BASE_REF:-main}}"
manifest=bins/latticed-proc/Cargo.toml
dirs=(bins/latticed-proc crates/hosts/proc-ipc crates/hosts/proc-state)

mb=$(git merge-base "$base" HEAD) || {
  echo "::error::no merge base between $base and HEAD (fetch the full history)"
  exit 1
}

changed=$(git diff --name-only "$mb" HEAD -- "${dirs[@]}" | grep -v '\.md$' || true)
if [[ -z "$changed" ]]; then
  echo "ok: no latticed-proc change since ${mb:0:12}"
  exit 0
fi

# $1 = TOML text, $2 = section header. Prints the section's `version` string, or
# `workspace` for `version.workspace = true`.
version_in() {
  awk -v sec="$2" '
    /^\[/ { s = ($0 == sec); next }
    s && /^version\.workspace[ \t]*=[ \t]*true/ { print "workspace"; exit }
    s && /^version[ \t]*=[ \t]*"/ { sub(/^version[ \t]*=[ \t]*"/, ""); sub(/".*/, ""); print; exit }
  ' <<<"$1"
}

# $1 = commit. Prints latticed-proc's version there, or nothing when the crate is absent.
proc_version_at() {
  local toml v
  toml=$(git show "$1:$manifest" 2>/dev/null) || return 0
  v=$(version_in "$toml" "[package]")
  if [[ "$v" == workspace ]]; then
    v=$(version_in "$(git show "$1:Cargo.toml")" "[workspace.package]")
  fi
  echo "$v"
}

old=$(proc_version_at "$mb")
new=$(proc_version_at HEAD)
semver='^([0-9]+)\.([0-9]+)\.([0-9]+)$'

if [[ ! "$new" =~ $semver ]]; then
  echo "::error::$manifest: version '$new' is not X.Y.Z"
  exit 1
fi
if [[ -z "$old" ]]; then
  echo "ok: latticed-proc is new since ${mb:0:12} (version $new)"
  exit 0
fi
if [[ ! "$old" =~ $semver ]]; then
  echo "::error::$manifest at ${mb:0:12}: version '$old' is not X.Y.Z"
  exit 1
fi

# $1, $2 = X.Y.Z. Succeeds when $1 > $2, part by part as numbers.
greater() {
  local a b i
  IFS=. read -r -a a <<<"$1"
  IFS=. read -r -a b <<<"$2"
  for i in 0 1 2; do
    ((10#${a[i]} > 10#${b[i]})) && return 0
    ((10#${a[i]} < 10#${b[i]})) && return 1
  done
  return 1
}

if greater "$new" "$old"; then
  echo "ok: latticed-proc $old -> $new"
  exit 0
fi
echo "::error::latticed-proc changed since ${mb:0:12} but its version did not grow ($old -> $new). Bump version in $manifest. Changed:"
echo "${changed//$'\n'/ }"
exit 1
