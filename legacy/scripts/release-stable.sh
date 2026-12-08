#!/bin/sh
# Refreshes the rolling `stable` release (D62; docs/specs/features/install-update.md rule 53h):
# for each binary package, the assets of its newest release `<package>-vX.Y.Z`, and
# versions.txt with one `<package> <build version>` line each. Creates `stable` when missing.
#   scripts/release-stable.sh [FILE...]   # FILEs (install.sh) are uploaded too
# Rereads every package each run, so a run that never ran (a cancelled pending one) loses
# nothing. A release without versions.txt is still uploading: `stable` keeps that package.
# A release with versions.txt but a missing asset also keeps the older line, and the run fails.
# Every run repairs: an asset missing from `stable` is copied again from the release its line
# names. Used by .github/workflows/release-artifacts.yml (job stable). Needs gh (GH_TOKEN,
# GH_REPO) and sort -V. Tests: scripts/release-stable-test.sh.
set -eu

PACKAGES="latticed latticed-proc lattice lattice-deck lattice-relay"
# Keep in sync with the binaries matrix of release-artifacts.yml.
TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl aarch64-apple-darwin x86_64-apple-darwin"
NOTES="The newest release of each binary; versions.txt lists their build versions. install.sh installs from here by default."

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM
failed=0

# The assets a release of package $1 must hold, each with its `.sha256`.
assets_of() { # $1 = package
  if [ "$1" = lattice-deck ]; then a="lattice-deck-aarch64-apple-darwin.zip"
  else a=""; for t in $TARGETS; do a="$a $1-$t.tar.gz"; done; fi
  for x in $a; do echo "$x"; echo "$x.sha256"; done
}

# Prints the assets of package $1 that release $2 lacks; release $2 itself if it is missing.
missing() { # $1 = package, $2 = tag
  have=$(gh release view "$2" --json assets --jq '.assets[].name' 2>/dev/null) || { echo "$2"; return 0; }
  for a in $(assets_of "$1"); do
    printf '%s\n' "$have" | grep -qxF "$a" || echo "$a"
  done
}

# Copies every asset of package $1 from release $2 into `stable`. Fails, copying nothing,
# when the release lacks one.
copy() { # $1 = package, $2 = tag
  gap=$(missing "$1" "$2")
  if [ -n "$gap" ]; then
    echo "::error::${1}: ${2} lacks $(echo $gap); stable keeps its older ${1}" >&2
    failed=1
    return 1
  fi
  rm -rf "$work/$1/assets"
  mkdir -p "$work/$1/assets"
  for a in $(assets_of "$1"); do
    gh release download "$2" --pattern "$a" --dir "$work/$1/assets"
  done
  gh release upload stable "$work/$1/assets"/* --clobber
}

if ! gh release view stable >/dev/null 2>&1; then
  gh release create stable --title "stable (rolling)" --notes "$NOTES" --latest=false
  echo "created stable"
fi
mkdir -p "$work/old"
gh release download stable --pattern versions.txt --dir "$work/old" 2>/dev/null || true
touch "$work/old/versions.txt"
tags=$(gh release list --limit 1000 --json tagName --jq '.[].tagName')

: > "$work/versions.txt"
for p in $PACKAGES; do
  old=$(awk -v p="$p" '$1 == p' "$work/old/versions.txt")
  line="$old"
  tag=$(printf '%s\n' "$tags" | grep -E "^${p}-v[0-9]+\.[0-9]+\.[0-9]+$" | sort -V | tail -n 1 || true)
  mkdir -p "$work/$p"
  if [ -z "$tag" ]; then
    echo "${p}: no release"
  elif ! gh release download "$tag" --pattern versions.txt --dir "$work/$p" 2>/dev/null; then
    echo "${p}: ${tag} has no versions.txt yet; stable keeps ${old:-nothing}"
  else
    new=$(awk -v p="$p" '$1 == p' "$work/$p/versions.txt")
    if [ -z "$new" ]; then
      echo "${p}: ${tag} versions.txt names no ${p}; stable keeps ${old:-nothing}"
    elif [ "$new" != "$old" ] && copy "$p" "$tag"; then
      echo "${p}: stable now has ${new#* } (${tag})"
      line="$new"
      echo "$line" >> "$work/versions.txt"
      continue
    fi
  fi
  # Repair: the kept line's assets must all be in stable.
  if [ -n "$line" ]; then
    v="${line#* }"
    if [ -n "$(missing "$p" stable)" ]; then
      copy "$p" "${p}-v${v%%+*}" && echo "${p}: repaired stable from ${p}-v${v%%+*}"
    else
      echo "${p}: stable has ${v}"
    fi
    echo "$line" >> "$work/versions.txt"
  fi
done

[ "$#" = 0 ] || gh release upload stable "$@" --clobber
# Last, in a call of its own: a reader never sees a line whose assets are not there yet.
gh release upload stable "$work/versions.txt" --clobber
cat "$work/versions.txt"
[ "$failed" = 0 ] || { echo "release-stable: some packages kept an older version (see the errors above)" >&2; exit 1; }
