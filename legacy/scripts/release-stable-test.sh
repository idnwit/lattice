#!/usr/bin/env bash
# Tests for scripts/release-stable.sh against a fake `gh` that keeps releases in a dir:
# creation, newest release by version, a release still uploading, a release missing an asset,
# repair of missing assets in stable, unchanged packages, and package names that prefix
# others (`lattice`, `lattice-relay`).
#
#   scripts/release-stable-test.sh
#
# Used by CI (.github/workflows/ci.yml, job release-scripts). Needs bash.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/release-stable.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export FAKE="$tmp/releases"
mkdir -p "$FAKE" "$tmp/bin"

# gh release {view,create,download,upload,list}: one dir per release under $FAKE; uploads are
# logged to $FAKE.log.
cat >"$tmp/bin/gh" <<'SH'
#!/bin/sh
set -eu
[ "$1" = release ] || { echo "fake gh: $*" >&2; exit 2; }
cmd=$2; shift 2
case "$cmd" in
  view)
    [ -d "$FAKE/$1" ] || exit 1
    case "$*" in *--json*) ls "$FAKE/$1" ;; esac ;;
  create) mkdir "$FAKE/$1" ;;
  list) ls "$FAKE" ;;
  download)
    tag=$1; shift; pat=""; dir=.
    while [ $# -gt 0 ]; do
      case "$1" in --pattern) pat=$2; shift 2 ;; --dir) dir=$2; shift 2 ;; *) shift ;; esac
    done
    [ -d "$FAKE/$tag" ] || { echo "release not found" >&2; exit 1; }
    n=0
    mkdir -p "$dir"
    for f in "$FAKE/$tag"/$pat; do
      [ -e "$f" ] || continue
      cp "$f" "$dir/"; n=$((n + 1))
    done
    [ "$n" -gt 0 ] || { echo "no assets match the file pattern" >&2; exit 1; }
    ;;
  upload)
    tag=$1; shift
    for f in "$@"; do
      case "$f" in --*) continue ;; esac
      cp "$f" "$FAKE/$tag/"; echo "$tag $(basename "$f")" >> "$FAKE.log"
    done
    ;;
  *) echo "fake gh: release $cmd" >&2; exit 2 ;;
esac
SH
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH"

fails=0
check() { # $1 = case, $2 = want, $3 = got
  if [ "$2" = "$3" ]; then echo "ok: $1"
  else echo "FAIL: $1"; echo "  want: $2"; echo "  got:  $3"; fails=$((fails + 1)); fi
}

# A binary release: every asset of the package and versions.txt (unless $3 = partial).
release() { # $1 = package, $2 = X.Y.Z, $3 = partial
  d="$FAKE/$1-v$2"
  mkdir -p "$d"
  if [ "$1" = lattice-deck ]; then assets="lattice-deck-aarch64-apple-darwin.zip"
  else
    assets=""
    for t in x86_64-unknown-linux-musl aarch64-unknown-linux-musl aarch64-apple-darwin x86_64-apple-darwin; do
      assets="$assets $1-$t.tar.gz"
    done
  fi
  for a in $assets; do echo "$1 $2" > "$d/$a"; echo "sum" > "$d/$a.sha256"; done
  [ "${3:-}" = partial ] || echo "$1 $2+abcdefabcdef" > "$d/versions.txt"
}
run() { : > "$FAKE.log"; (cd "$tmp" && "$script" "$@" >/dev/null 2>&1); }
uploads() { grep -c "^stable $1" "$FAKE.log" || true; }
stable() { cat "$FAKE/stable/versions.txt"; }

release latticed 0.1.0
release latticed 0.1.9
release latticed 0.1.10
release lattice-relay 0.2.0
release lattice-deck 0.1.0 partial
echo "#!/bin/sh" > "$tmp/install.sh"
run install.sh
check "creates stable; newest by version; no lattice from lattice-relay; partial skipped" \
  "latticed 0.1.10+abcdefabcdef
lattice-relay 0.2.0+abcdefabcdef" "$(stable)"
check "assets of the newest release" "latticed 0.1.10" \
  "$(cat "$FAKE/stable/latticed-x86_64-unknown-linux-musl.tar.gz")"
check "extra files are uploaded" "yes" "$([ -e "$FAKE/stable/install.sh" ] && echo yes)"

echo "lattice-deck 0.1.0+abcdefabcdef" > "$FAKE/lattice-deck-v0.1.0/versions.txt"
run
check "a finished upload joins stable with its assets only" "stable lattice-deck-aarch64-apple-darwin.zip
stable lattice-deck-aarch64-apple-darwin.zip.sha256
stable versions.txt" "$(sort "$FAKE.log")"
check "a finished upload joins stable" "latticed 0.1.10+abcdefabcdef
lattice-deck 0.1.0+abcdefabcdef
lattice-relay 0.2.0+abcdefabcdef" "$(stable)"

release latticed 0.1.11 partial
run
check "a newer release still uploading keeps the older line" "latticed 0.1.10+abcdefabcdef
lattice-deck 0.1.0+abcdefabcdef
lattice-relay 0.2.0+abcdefabcdef" "$(stable)"
check "and its assets" "latticed 0.1.10" \
  "$(cat "$FAKE/stable/latticed-x86_64-unknown-linux-musl.tar.gz")"

release latticed-proc 1.0.2
release lattice 0.1.1
run
check "latticed-proc and lattice beside latticed and lattice-relay" "latticed 0.1.10+abcdefabcdef
latticed-proc 1.0.2+abcdefabcdef
lattice 0.1.1+abcdefabcdef
lattice-deck 0.1.0+abcdefabcdef
lattice-relay 0.2.0+abcdefabcdef" "$(stable)"
check "only the changed packages upload" "8 8 0" "$(uploads "lattice-[ax]") $(uploads latticed-proc-) $(uploads "latticed-[ax]")"

# versions.txt is there, but an asset is missing (an upload cut short): stable keeps the
# older line and the run fails; the other packages still update.
release latticed 0.1.12
rm "$FAKE/latticed-v0.1.12/latticed-aarch64-apple-darwin.tar.gz.sha256"
release lattice-relay 0.2.1
if run; then st=0; else st=$?; fi
check "a release missing an asset fails the run" "1" "$st"
check "and keeps the older line; others update" "latticed 0.1.10+abcdefabcdef
latticed-proc 1.0.2+abcdefabcdef
lattice 0.1.1+abcdefabcdef
lattice-deck 0.1.0+abcdefabcdef
lattice-relay 0.2.1+abcdefabcdef" "$(stable)"
check "and copies none of its assets" "0" "$(uploads "latticed-[ax]")"
rm -r "$FAKE/latticed-v0.1.12"

# An asset missing from stable is copied again from the release its line names.
rm "$FAKE/stable/latticed-proc-x86_64-apple-darwin.tar.gz"
run
check "a missing stable asset is repaired" "latticed-proc 1.0.2" \
  "$(cat "$FAKE/stable/latticed-proc-x86_64-apple-darwin.tar.gz" 2>/dev/null)"
check "and the other packages are left alone" "0 0" "$(uploads "latticed-[ax]") $(uploads lattice-relay-)"

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
