#!/usr/bin/env bash
# What scripts/render-settings-tables.sh renders, accepts and refuses: a small scratch tree for the
# rendering itself, and the repository's own documents for "they are as rendered".
# The backticks in the expected rows are Markdown's, not the shell's.
# shellcheck disable=SC2016
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "${scratch:?}"' EXIT
failures=0
render="$here/render-settings-tables.sh"
runbook=$scratch/tree/docs/runbook-hosted-control-plane.md
readme=$scratch/tree/control-plane/README.md

pass() { echo "ok   $1"; }
fail() {
  echo "FAIL $1"
  [ -f "$scratch/out" ] && cat "$scratch/out"
  failures=$((failures + 1))
}

contains() { grep -qF -- "$2" "$1"; }

# A scratch tree: a file of settings and the two documents, each with markers.
tree() {
  rm -rf "${scratch:?}/tree"
  mkdir -p "$scratch/tree/deploy" "$scratch/tree/docs" "$scratch/tree/control-plane"
  cat >"$scratch/tree/deploy/settings.txt" <<'SETTINGS'
# a comment
HEPH_ONE | secret | secret | none | The first, with a | in its doc
HEPH_TWO | variable | int:1-9 | 3 | The second

HEPH_THREE | local | flag:on/off | on | The third
HEPH_FOUR | external | path | none | The fourth
SETTINGS
  cat >"$runbook" <<'DOC'
Before.

1. A step:

   <!-- settings:begin classes=secret,variable -->
   | stale |
   <!-- settings:end -->

   After the step.
DOC
  cat >"$readme" <<'DOC'
# Readme

<!-- settings:begin -->
<!-- settings:end -->

Prose that stays.
DOC
}

# expect_refused <description> <text the failure must hold>: the last command's output is in $scratch/out.
refused() {
  local description=$1 reason=$2
  if "$render" "${@:3}" >"$scratch/out" 2>&1; then
    fail "$description: it passed"
  elif grep -qF -- "$reason" "$scratch/out"; then
    pass "$description"
  else
    fail "$description: it failed, but not for that reason"
  fi
}

# The repository's own documents agree with the file.
if "$render" --check "$root" >"$scratch/out" 2>&1; then
  pass "the repository's documents are as the file renders them"
else
  fail "the repository's documents are as the file renders them"
fi

tree
refused "a stale table is refused" "differs from deploy/settings.txt" --check "$scratch/tree"

"$render" --write "$scratch/tree" >"$scratch/out" 2>&1
if contains "$runbook" '   | `HEPH_ONE` | secret | `secret` | none | The first, with a \| in its doc |' &&
  contains "$runbook" '   | `HEPH_TWO` | variable | `int:1-9` | `3` | The second |'; then
  pass "write renders the rows of the classes asked for, indented as the marker is, a pipe escaped"
else
  fail "write renders the rows of the classes asked for"
  cat "$runbook"
fi
if contains "$runbook" HEPH_THREE || contains "$runbook" HEPH_FOUR; then
  fail "a class not asked for is left out"
else
  pass "a class not asked for is left out"
fi
if contains "$readme" '| `HEPH_FOUR` | external | `path` | none | The fourth |' && contains "$readme" 'Prose that stays.'; then
  pass "with no classes every one is rendered, and the prose beside the markers is kept"
else
  fail "with no classes every one is rendered"
fi
if contains "$runbook" 'After the step.' && contains "$runbook" 'Before.'; then
  pass "write keeps the text around the markers"
else
  fail "write keeps the text around the markers"
fi
if "$render" --check "$scratch/tree" >"$scratch/out" 2>&1; then
  pass "after write, check passes"
else
  fail "after write, check passes"
fi
cp "$readme" "$scratch/before"
"$render" --write "$scratch/tree" >"$scratch/out" 2>&1
if cmp -s "$readme" "$scratch/before"; then
  pass "write twice changes nothing"
else
  fail "write twice changes nothing"
fi

# A planted drift in a document, and a change of the file, are each seen.
sed -i.bak 's/| The third |/| The 3rd |/' "$readme"
refused "a hand edit of a rendered row is refused, naming the document" "control-plane/README.md" --check "$scratch/tree"

tree
"$render" --write "$scratch/tree" >/dev/null 2>&1
sed -i.bak 's/^HEPH_TWO | variable | int:1-9 | 3 | The second/HEPH_TWO | variable | int:1-9 | 5 | The second, changed/' "$scratch/tree/deploy/settings.txt"
refused "a change of the file not in the documents is refused, naming the runbook" "docs/runbook-hosted-control-plane.md" --check "$scratch/tree"
refused "a change of the file not in the documents is refused, naming the README" "control-plane/README.md" --check "$scratch/tree"
printf 'HEPH_FIVE | variable | text | none | Added later\n' >>"$scratch/tree/deploy/settings.txt"
"$render" --write "$scratch/tree" >/dev/null 2>&1
if contains "$runbook" '`HEPH_FIVE`' && contains "$readme" '`HEPH_FIVE`'; then
  pass "a setting added to the file is rendered with no other change"
else
  fail "a setting added to the file is rendered with no other change"
fi

# What cannot be rendered.
tree
printf '# Readme\n\nNo table.\n' >"$readme"
refused "a document with no markers is refused" "has no <!-- settings:begin" --check "$scratch/tree"

tree
sed -i.bak 's/<!-- settings:end -->//' "$readme"
refused "a begin with no end is refused" "has no settings:end" --check "$scratch/tree"

tree
sed -i.bak 's/classes=secret,variable/classes=secret,bogus/' "$runbook"
refused "an unknown class is refused" "unknown class bogus" --check "$scratch/tree"

refused "no mode is refused" "usage:"

((failures == 0)) && echo "all passed"
exit $((failures > 0))
