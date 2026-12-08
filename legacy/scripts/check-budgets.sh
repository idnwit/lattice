#!/usr/bin/env bash
# Check the per-crate line budgets (.rules/architecture.md › Budgets).
#
# Counting rule (tests excluded): the physical lines (as `wc -l`) of every `*.rs` file under the
# crate's `src/`, plus `build.rs`, minus
# - each inline test module: a `mod NAME {` whose attributes include `#[cfg(test)]`, from its
#   first attribute line through its closing `}` at the same indent (a trailing `// comment`
#   may follow it). A test module with no such closing line fails the check;
# - each test-only file: a `mod NAME;` whose attributes include `#[cfg(test)]` excludes
#   `NAME.rs`, `NAME/mod.rs` and everything under `NAME/` next to the declaring module's file
#   (the declaration and its attribute lines too);
# Attributes are recognised only as contiguous single-line `#[...]` lines right above the
# `mod`; a module whose attributes span lines or are split by comments counts in full.
# - the `tests/`, `benches/` and `examples/` dirs (never read: only `src/` counts).
# Blank lines, comments and docs count. `#[cfg(test)]` on anything but a `mod` counts.
#
#   scripts/check-budgets.sh [CRATE_DIR=LIMIT ...]
#
# An argument overrides a crate's limit (to see the check fail: `bins/latticed-proc=100`) or
# adds a crate dir. Used by CI (.github/workflows/ci.yml, job budgets). Tests:
# scripts/check-budgets-test.sh. Needs bash, find and awk.
set -euo pipefail

cd "$(dirname "$0")/.."

# Crate dir and its limit. Keep in sync with .rules/architecture.md › Budgets.
budgets=(
  "bins/latticed-proc=1500"
  "crates/hosts/proc/wire=500"
  "crates/hosts/proc/ipc=1500"
  "crates/hosts/proc/state=1500"
  "crates/net/link=6000"
  "crates/net/link-session=1350"
)

for arg in "$@"; do
  [[ "$arg" == *=* ]] || { echo "usage: $0 [CRATE_DIR=LIMIT ...]" >&2; exit 2; }
  found=0
  for i in "${!budgets[@]}"; do
    if [[ "${budgets[i]%%=*}" == "${arg%%=*}" ]]; then
      budgets[i]=$arg
      found=1
    fi
  done
  [[ $found -eq 1 ]] || budgets+=("$arg")
done

# Prints, for each `#[cfg(test)] mod NAME;` in file $1, the path prefixes it makes test-only.
test_files_of() {
  local dir
  case "$(basename "$1")" in
    lib.rs | main.rs | mod.rs) dir=$(dirname "$1") ;;
    *) dir="${1%.rs}" ;;
  esac
  awk -v dir="$dir" '
    /^[ \t]*#\[/ { if ($0 ~ /#\[cfg\(test\)\]/) t = 1; next }
    t && /^[ \t]*(pub(\([^)]*\))? )?mod [A-Za-z0-9_]+;/ {
      name = $0; sub(/^[ \t]*(pub(\([^)]*\))? )?mod /, "", name); sub(/;.*/, "", name)
      print dir "/" name ".rs"; print dir "/" name "/"
    }
    { t = 0 }
  ' "$1"
}

# Prints the counted lines of file $1: all lines minus its test modules.
count_file() {
  awk -v f="$1" '
    function flush() { n += held; held = 0 }
    skip {
      sub(/\r$/, "")
      if ($0 ~ ("^" indent "}[ \t]*(//.*)?$")) skip = 0
      next
    }
    /^[ \t]*#\[/ {
      if (!held) { t = 0; indent = $0; sub(/[^ \t].*/, "", indent) }
      held++
      if ($0 ~ /#\[cfg\(test\)\]/) t = 1
      next
    }
    t && /^[ \t]*(pub(\([^)]*\))? )?mod [A-Za-z0-9_]+[ \t]*\{[ \t]*$/ { held = 0; t = 0; skip = 1; start = NR; next }
    t && /^[ \t]*(pub(\([^)]*\))? )?mod [A-Za-z0-9_]+;/ { held = 0; t = 0; next }
    { flush(); t = 0; n++ }
    END {
      if (skip) { print "::error::" f ": test module from line " start " has no closing brace at its indent" > "/dev/stderr"; exit 1 }
      flush(); print n + 0
    }
  ' "$1"
}

# Prints the budgeted line count of the crate in dir $1.
count_crate() {
  local files f prefix total=0 excluded n
  files=$(find "$1/src" -name '*.rs' -type f | sort)
  [[ -f "$1/build.rs" ]] && files+=$'\n'"$1/build.rs"
  excluded=$(for f in $files; do test_files_of "$f"; done)
  for f in $files; do
    for prefix in $excluded; do
      if [[ "$f" == "$prefix" || ("$prefix" == */ && "$f" == "$prefix"*) || "$f" == "${prefix%.rs}/mod.rs" ]]; then
        continue 2
      fi
    done
    n=$(count_file "$f") || return 1
    total=$((total + n))
  done
  echo "$total"
}

status=0
for b in "${budgets[@]}"; do
  dir=${b%%=*}
  limit=${b#*=}
  if [[ ! -d "$dir/src" ]]; then
    echo "::error::$dir: no src/ dir"
    status=1
    continue
  fi
  if ! lines=$(count_crate "$dir"); then
    status=1
    continue
  fi
  if ((lines > limit)); then
    echo "::error::$dir: $lines lines, over its budget of $limit (tests excluded; .rules/architecture.md › Budgets)"
    status=1
  else
    echo "ok: $dir: $lines / $limit lines"
  fi
done
exit $status
