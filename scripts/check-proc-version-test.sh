#!/usr/bin/env bash
# Tests for scripts/check-proc-version.sh on fake diffs: each case builds a throwaway git
# repo with a `main` branch and a PR branch, then runs the check against `main`.
#
#   scripts/check-proc-version-test.sh
#
# Used by CI (.github/workflows/ci.yml, job proc-version). Needs git.
set -euo pipefail

check="$(cd "$(dirname "$0")" && pwd)/check-proc-version.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
n=0

# $1 = repo dir. A workspace at 0.1.0 whose latticed-proc inherits the workspace version.
init_repo() {
  mkdir -p "$1"
  cd "$1"
  git init -q -b main
  git config user.name test
  git config user.email test@example.invalid
  mkdir -p bins/latticed-proc/src crates/hosts/proc/{wire,ipc}/src crates/hosts/proc/state/tests bins/latticed/src
  printf '[workspace]\nmembers = ["bins/*"]\n\n[workspace.package]\nversion = "0.1.0"\n' >Cargo.toml
  printf '[package]\nname = "latticed-proc"\nversion.workspace = true\n\n[dependencies]\nrustix = { version = "1" }\n' \
    >bins/latticed-proc/Cargo.toml
  echo 'fn main() {}' >bins/latticed-proc/src/main.rs
  echo '// wire' >crates/hosts/proc/wire/src/lib.rs
  echo '// ipc' >crates/hosts/proc/ipc/src/lib.rs
  echo '// state test' >crates/hosts/proc/state/tests/core.rs
  echo 'fn main() {}' >bins/latticed/src/main.rs
  git add -A
  git commit -q -m base
}

# $1 = version: give latticed-proc its own version.
set_version() {
  sed -i.bak -e "s/^version.workspace = true$/version = \"$1\"/" -e "s/^version = \"[^\"]*\"$/version = \"$1\"/" \
    bins/latticed-proc/Cargo.toml
  rm bins/latticed-proc/Cargo.toml.bak
}

commit() { git add -A && git commit -q -m "$1"; }

# $1 = expected (pass|fail), $2 = case name. Runs the check in the current repo.
expect() {
  n=$((n + 1))
  if out=$("$check" main 2>&1); then got=pass; else got=fail; fi
  if [[ "$got" == "$1" ]]; then
    echo "ok $n - $2"
  else
    echo "not ok $n - $2: expected $1, got $got"
    echo "$out" | sed 's/^/    /'
    failed=1
  fi
}

# Each case: a fresh repo, a PR branch off main, then the change.
case_repo() { init_repo "$tmp/$1" && git checkout -q -b pr; }

case_repo untouched
echo 'fn main() { }' >bins/latticed/src/main.rs
commit "other crate only"
expect pass "a change outside the proc crates needs no bump"

case_repo docs-only
echo '# notes' >bins/latticed-proc/README.md
echo '# notes' >crates/hosts/proc/ipc/AGENTS.md
commit "docs only"
expect pass "a *.md change needs no bump"

case_repo ipc-no-bump
echo '// ipc 2' >crates/hosts/proc/ipc/src/lib.rs
commit "ipc change"
expect fail "a proc-ipc change without a bump fails"

case_repo wire-no-bump
echo '// wire 2' >crates/hosts/proc/wire/src/lib.rs
commit "wire change"
expect fail "a proc-wire change without a bump fails"

case_repo composite-file-no-bump
echo 'exports = []' >crates/hosts/proc/brickie.toml
commit "composite design file"
expect fail "a non-*.md file of the proc composite needs a bump"

case_repo state-test-no-bump
echo '// state test 2' >crates/hosts/proc/state/tests/core.rs
commit "test only"
expect fail "a test-only change still needs a bump"

case_repo proc-no-bump
echo 'fn main() { let _x = 1; }' >bins/latticed-proc/src/main.rs
commit "proc change"
expect fail "a latticed-proc change without a bump fails"

case_repo from-workspace
echo '// ipc 2' >crates/hosts/proc/ipc/src/lib.rs
set_version 1.0.0
commit "own version"
expect pass "own version 1.0.0 is greater than the inherited 0.1.0"

case_repo same-version
set_version 1.0.0
commit "own version"
git checkout -q main && git merge -q --ff-only pr && git checkout -q pr
echo '// state 2' >crates/hosts/proc/state/tests/core.rs
commit "state change, no bump"
expect fail "an equal version fails"

case_repo lower
set_version 1.2.0
commit "own version"
git checkout -q main && git merge -q --ff-only pr && git checkout -q pr
set_version 1.1.9
commit "lower"
expect fail "a lower version fails"

case_repo numeric
set_version 1.9.0
commit "own version"
git checkout -q main && git merge -q --ff-only pr && git checkout -q pr
set_version 1.10.0
commit "minor bump"
expect pass "1.10.0 is greater than 1.9.0 (numeric, not text)"

case_repo prerelease
set_version 1.0.0
commit "own version"
git checkout -q main && git merge -q --ff-only pr && git checkout -q pr
set_version 1.0.1-rc.1
commit "pre-release"
expect fail "a version that is not X.Y.Z fails"

case_repo merge-base
set_version 1.0.0
commit "own version"
git checkout -q main && git merge -q --ff-only pr
set_version 1.1.0
commit "main moves on"
git checkout -q pr
echo '// ipc 2' >crates/hosts/proc/ipc/src/lib.rs
set_version 1.0.1
commit "bump from the merge base"
expect pass "the bump counts against the merge base, not the base tip"

case_repo no-proc-yet
git rm -q -r bins/latticed-proc crates/hosts/proc
commit "drop the proc crates"
git checkout -q main && git merge -q --ff-only pr && git checkout -q pr
mkdir -p bins/latticed-proc/src
printf '[package]\nname = "latticed-proc"\nversion = "1.0.0"\n' >bins/latticed-proc/Cargo.toml
echo 'fn main() {}' >bins/latticed-proc/src/main.rs
commit "new crate"
expect pass "a crate new since the merge base passes"

[[ $failed -eq 0 ]] && echo "all $n cases passed"
exit $failed
