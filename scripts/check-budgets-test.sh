#!/usr/bin/env bash
# Tests for the counting rule of scripts/check-budgets.sh on a fake crate: inline and file
# test modules, a nested test-only dir and tests/ are excluded; everything else counts.
#
#   scripts/check-budgets-test.sh
#
# Used by CI (.github/workflows/ci.yml, job budgets). Needs bash.
set -euo pipefail

check="$(cd "$(dirname "$0")" && pwd)/check-budgets.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
crate="$tmp/c"
mkdir -p "$crate/src/a/b" "$crate/src/tests" "$crate/tests"

# Counted: lines 1-3, `fn after`, and the cfg(test) fn with its attribute (not a module): 6.
cat >"$crate/src/lib.rs" <<'RS'
//! Docs count.
mod a;

#[cfg(test)]
mod tests;
#[cfg(test)]
#[allow(dead_code)]
mod inline {
    fn t() {}
    mod deep {
    }
}
fn after() {}
#[cfg(test)]
fn helper() {}
    #[cfg(test)]
    mod indented {
        fn x() {}
    } // indented
RS
# Counted: 1 line. `b` and everything under `a/b/` are test-only.
printf 'fn a() {}\n#[cfg(test)]\nmod b;\n' >"$crate/src/a.rs"
printf 'fn b() {}\nmod c;\n' >"$crate/src/a/b.rs"
printf 'fn c() {}\n' >"$crate/src/a/b/c.rs"
printf 'fn t() {}\nmod model;\n' >"$crate/src/tests.rs"
printf 'fn m() {}\n' >"$crate/src/tests/model.rs"
printf 'fn it() {}\n' >"$crate/tests/it.rs"
want=7

failed=0
out=$("$check" "$crate=$want" 2>&1) || true
if grep -qx "ok: $crate: $want / $want lines" <<<"$out"; then
  echo "ok 1 - counts $want lines at a limit of $want"
else
  echo "not ok 1 - counts $want lines at a limit of $want"
  grep -F "$crate" <<<"$out" | sed 's/^/    /'
  failed=1
fi
out=$("$check" "$crate=$((want - 1))" 2>&1) && status=0 || status=$?
if [[ $status -ne 0 ]] && grep -qF "::error::$crate: $want lines, over its budget of $((want - 1))" <<<"$out"; then
  echo "ok 2 - fails one line over the limit"
else
  echo "not ok 2 - fails one line over the limit"
  grep -F "$crate" <<<"$out" | sed 's/^/    /'
  failed=1
fi
# A test module without a closing brace at its indent must fail, never count 0.
bad="$tmp/bad"
mkdir -p "$bad/src"
printf '#[cfg(test)]\nmod tests {\n fn t() {}\n  }\nfn a() {}\n' >"$bad/src/lib.rs"
out=$("$check" "$bad=100" 2>&1) && status=0 || status=$?
if [[ $status -ne 0 ]] && grep -qF "::error::$bad/src/lib.rs: test module from line 2" <<<"$out"; then
  echo "ok 3 - an unclosed test module fails the check"
else
  echo "not ok 3 - an unclosed test module fails the check"
  grep -F "$bad" <<<"$out" | sed 's/^/    /'
  failed=1
fi
[[ $failed -eq 0 ]] && echo "all 3 cases passed"
exit $failed
