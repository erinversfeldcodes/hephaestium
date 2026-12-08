#!/usr/bin/env bash
# What scripts/check-settings.sh accepts and refuses, against a scratch copy of the files it reads.
# The edits are Python, and the $ and ` in them are not the shell's.
# shellcheck disable=SC2016
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

workflow=.github/workflows/deploy-production.yml
files=(deploy/settings.txt control-plane/config/runtime.exs "$workflow"
  docs/runbook-hosted-control-plane.md control-plane/README.md scripts/deploy-control-plane.sh)

fresh() {
  rm -rf "${scratch:?}/tree"
  local entry
  for entry in "${files[@]}"; do
    mkdir -p "$scratch/tree/$(dirname "$entry")"
    cp "$root/$entry" "$scratch/tree/$entry"
  done
}

# refuses <description> <file> <python expression of s> <expected>: the edit is made and the check
# must fail and say why.
refuses() {
  local description=$1 file=$2 edit=$3 expected=$4
  fresh
  python3 -I - "$scratch/tree/$file" "$edit" <<'PYTHON'
import sys
path, edit = sys.argv[1], sys.argv[2]
s = open(path).read()
# The edit is one of this file's own literals, never input from anywhere else.
s = eval(edit)
open(path, "w").write(s)
PYTHON
  if "$here/check-settings.sh" "$scratch/tree" >"$scratch/out" 2>&1; then
    echo "FAIL $description: the check passed"
    failures=$((failures + 1))
  elif grep -q "$expected" "$scratch/out"; then
    echo "ok   $description"
  else
    echo "FAIL $description: it failed, but not for that reason"
    cat "$scratch/out"
    failures=$((failures + 1))
  fi
}

fresh
if "$here/check-settings.sh" "$scratch/tree" >"$scratch/out" 2>&1; then
  echo "ok   the files as they are agree"
else
  echo "FAIL the files as they are agree"
  cat "$scratch/out"
  failures=$((failures + 1))
fi

refuses "a setting the workflow does not give" "$workflow" \
  's.replace("      HEPH_CLOSURES: ${{ vars.HEPH_CLOSURES }}\n","")' "does not give HEPH_CLOSURES"
refuses "a setting given from the wrong place" "$workflow" \
  's.replace("vars.HEPH_REVIEWS","secrets.HEPH_REVIEWS")' "does not give HEPH_REVIEWS from vars"
refuses "a setting runtime.exs does not read" control-plane/config/runtime.exs \
  's.replace("HEPH_SEARCH","HEPH_SEEK")' "does not read HEPH_SEARCH"
refuses "a setting the runbook has no row for" docs/runbook-hosted-control-plane.md \
  's.replace("| `HEPH_REVISIONS` |","| `HEPH_REVS` |")' "no table row for HEPH_REVISIONS"
refuses "a setting the README has no row for" control-plane/README.md \
  's.replace("| `HEPH_PREPUSH_ROUNDS` |","| `HEPH_PREPUSH` |")' "no table row for HEPH_PREPUSH_ROUNDS"
refuses "a rendered row of the runbook edited by hand" docs/runbook-hosted-control-plane.md \
  's.replace("| variable | `int:0-` | none | Revisions a failing pull request gets","| variable | `int:0-` | none | Revisions a failing pull request is given")' "differs from deploy/settings.txt"
refuses "a rendered row of the README edited by hand" control-plane/README.md \
  's.replace("| local | `int:0-` | `2` |","| local | `int:0-` | `3` |")' "differs from deploy/settings.txt"
refuses "a name the runbook holds and the file lacks" docs/runbook-hosted-control-plane.md \
  's+"\nHEPH_STRAY_SETTING is mentioned.\n"' "names HEPH_STRAY_SETTING"
refuses "a name the script holds and the file lacks" scripts/deploy-control-plane.sh \
  's+"\n# HEPH_STRAY_SETTING\n"' "names HEPH_STRAY_SETTING"
refuses "a setting listed twice" deploy/settings.txt \
  's+"\nHEPH_REVIEWS | variable | repos | none | again\n"' "HEPH_REVIEWS is listed twice"
refuses "a kind that is not one" deploy/settings.txt \
  's.replace("| variable | repos | none | Repositories whose pull requests are reviewed","| variable | reposs | none | Repositories whose pull requests are reviewed")' "kind 'reposs'"

((failures == 0)) && echo "all passed"
exit $((failures > 0))
