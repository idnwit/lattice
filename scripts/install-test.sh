#!/usr/bin/env bash
# Tests for install.sh channels and per-binary updates (docs/specs/features/install-update.md
# rules 53a-53h) against a release mirror on disk (LATTICE_RELEASES_URL=file://...), served
# by a fake `curl` that answers HTTP codes, with fake binaries that print their `--version`.
# Linux x86_64, worker and relay, --no-service.
#
#   scripts/install-test.sh
#
# Used by CI (.github/workflows/ci.yml, job release-scripts). Needs bash, curl, tar.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
rel="$tmp/releases/download"
target=x86_64-unknown-linux-musl
export HOME="$tmp/home" LATTICE_DATA_DIR="$tmp/data" LATTICE_RELEASES_URL="file://$tmp/releases"
export LATTICE_TEST_OS=Linux LATTICE_TEST_ARCH=x86_64
mkdir -p "$HOME" "$rel" "$tmp/path"
bin="$tmp/bin"

# curl [-f...] [-o FILE] [-w '%{http_code}'] URL over the file:// mirror: a file answers 200,
# `<file>.http` holding a code answers that code, anything else 404. As curl: with -f an
# error status exits 22; without it the code is printed and the exit is 0.
cat >"$tmp/path/curl" <<'SH'
#!/bin/sh
fail=0; out=""; fmt=""; url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out=$2; shift 2 ;;
    -w) fmt=$2; shift 2 ;;
    -*f*) fail=1; shift ;;
    -*) shift ;;
    *) url=$1; shift ;;
  esac
done
path=${url#file://}
if [ -f "$path.http" ]; then code=$(cat "$path.http")
elif [ -f "$path" ]; then code=200
else code=404; fi
[ "$code" != 200 ] || cp "$path" "$out"
[ "$code" = 200 ] || [ "$fail" = 0 ] || { echo "curl: (22) The requested URL returned error: $code" >&2; exit 22; }
[ -z "$fmt" ] || printf '%s' "$code"
SH
chmod 755 "$tmp/path/curl"
export PATH="$tmp/path:$PATH"

# Publishes binary $2 at build version $3 into channel $1 and lists it in its versions.txt.
publish() { # $1 = channel, $2 = binary, $3 = build version
  d="$rel/$1"
  mkdir -p "$d" "$tmp/build"
  cat >"$tmp/build/$2" <<SH
#!/bin/sh
case "\$1" in
  --version) echo "$2 $3" ;;
  config) echo "relay.addr = none" ;;
esac
SH
  chmod 755 "$tmp/build/$2"
  tar -C "$tmp/build" -czf "$d/$2-${target}.tar.gz" "$2"
  "$root/scripts/sha256-files.sh" "$d/$2-${target}.tar.gz"
  touch "$d/versions.txt"
  grep -v "^$2 " "$d/versions.txt" > "$d/versions.new" || true
  echo "$2 $3" >> "$d/versions.new"
  mv "$d/versions.new" "$d/versions.txt"
}

install() { "$root/install.sh" --bin-dir "$bin" --relay none --no-service "$@" 2>&1; }

fails=0
has() { # $1 = case, $2 = text expected in $3
  case "$3" in *"$2"*) echo "ok: $1" ;; *) echo "FAIL: $1: no '$2' in:"; echo "$3"; fails=$((fails + 1)) ;; esac
}
lacks() { # $1 = case, $2 = text not expected in $3
  case "$3" in *"$2"*) echo "FAIL: $1: '$2' in:"; echo "$3"; fails=$((fails + 1)) ;; *) echo "ok: $1" ;; esac
}

for b in latticed latticed-proc lattice lattice-relay; do publish dev "$b" "0.1.0+aaaaaaaaaaaa"; done

out=$(install worker)
has "no stable release falls back to dev" "no stable release yet, using the rolling dev build" "$out"
has "first install downloads latticed" "installed $bin/latticed 0.1.0+aaaaaaaaaaaa" "$out"
has "first install downloads latticed-proc" "installed $bin/latticed-proc 0.1.0+aaaaaaaaaaaa" "$out"
has "first install downloads lattice" "installed $bin/lattice 0.1.0+aaaaaaaaaaaa" "$out"
lacks "worker installs no relay" "lattice-relay" "$out"

out=$(install worker --version dev)
has "an equal build version is current" "latticed 0.1.0+aaaaaaaaaaaa is current" "$out"
lacks "an equal build version downloads nothing" "installed $bin/" "$out"

for b in latticed latticed-proc lattice lattice-relay; do publish stable "$b" "0.1.0+aaaaaaaaaaaa"; done
publish stable latticed-proc "1.0.2+bbbbbbbbbbbb"
out=$(install worker --version latest)
has "latest means stable" "version:    stable" "$out"
has "a changed binary is downloaded" "installed $bin/latticed-proc 1.0.2+bbbbbbbbbbbb" "$out"
has "the others stay" "lattice 0.1.0+aaaaaaaaaaaa is current" "$out"
lacks "only the changed binary is replaced" "installed $bin/latticed " "$out"
has "the replaced latticed-proc is kept" "latticed-proc 0.1.0+aaaaaaaaaaaa" "$("$bin/latticed-proc.prev" --version)"

out=$(install relay)
has "relay installs lattice-relay" "installed $bin/lattice-relay 0.1.0+aaaaaaaaaaaa" "$out"

publish stable latticed "0.1.1+cccccccccccc"
echo "0000  latticed-${target}.tar.gz" > "$rel/stable/latticed-${target}.tar.gz.sha256"
if out=$(install worker); then st=0; else st=$?; fi
has "a bad checksum fails" "checksum mismatch for latticed-${target}.tar.gz" "$out"
has "a bad checksum exits non-zero" "1" "$st"
has "a bad checksum keeps the binary" "latticed 0.1.0+aaaaaaaaaaaa" "$("$bin/latticed" --version)"

publish stable lattice "0.1.1+cccccccccccc"
grep -v '^lattice ' "$rel/stable/versions.txt" > "$tmp/v" && mv "$tmp/v" "$rel/stable/versions.txt"
"$root/scripts/sha256-files.sh" "$rel/stable/latticed-${target}.tar.gz"
if out=$(install worker); then st=0; else st=$?; fi
has "a binary missing from versions.txt fails" "versions.txt lists no lattice" "$out"
has "a missing line replaces nothing" "latticed 0.1.0+aaaaaaaaaaaa" "$("$bin/latticed" --version)"
lacks "a missing line replaces nothing, said" "installed $bin/" "$out"
echo "lattice 0.1.1+cccccccccccc" >> "$rel/stable/versions.txt"

echo 500 > "$rel/stable/versions.txt.http"
if out=$(install worker); then st=0; else st=$?; fi
has "a stable server error does not fall back" "HTTP 500" "$out"
lacks "a stable server error does not fall back, said" "using the rolling dev build" "$out"
has "a stable server error exits non-zero" "1" "$st"
rm "$rel/stable/versions.txt.http"

# An old latticed-proc without --version serves instead of answering: a timeout means replace.
printf '#!/bin/sh\nexec sleep 30\n' > "$bin/latticed-proc"
start=$(date +%s)
out=$(install worker)
has "a hanging --version is replaced" "installed $bin/latticed-proc 1.0.2+bbbbbbbbbbbb" "$out"
has "a hanging --version is cut short" "yes" "$([ $(( $(date +%s) - start )) -lt 15 ] && echo yes)"
has "all of a run is replaced together" "installed $bin/latticed 0.1.1+cccccccccccc" "$out"

if out=$(install worker --version v0.1.0); then st=0; else st=$?; fi
has "a version tag is refused" "invalid --version 'v0.1.0' (use stable or dev)" "$out"

out=$(LATTICE_RELEASES_URL="file://$tmp/nowhere" "$root/install.sh" --bin-dir "$bin" --relay none --dry-run worker 2>&1)
has "dry run uses no network" "version:    stable (dev when no stable release exists)" "$out"
has "dry run names the installed version and the asset" \
  "latticed: installed 0.1.1+cccccccccccc; from file://$tmp/nowhere/download/stable/latticed-${target}.tar.gz unless stable lists 0.1.1+cccccccccccc" "$out"
has "dry run restarts latticed only when stale" "# if latticed or latticed-proc changed, or latticed-proc upgraded:" "$out"
has "dry run upgrades a running latticed-proc" "# if lattice-proc.service is active:" "$out"
lacks "the upgrade does not wait for a replaced binary" "# if latticed-proc changed and" "$out"

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
