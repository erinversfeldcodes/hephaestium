#!/usr/bin/env bash
# What scripts/check-guardrails-table.sh accepts and refuses, against a scratch copy of the files.
# The backticks in the edits are the document's, not the shell's.
# shellcheck disable=SC2016
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

fresh() {
  rm -rf "${scratch:?}/tree"
  mkdir -p "$scratch/tree/docs" "$scratch/tree/redteam"
  cp "$root/docs/guardrails.md" "$scratch/tree/docs/"
  cp -R "$root/redteam/attacks" "$scratch/tree/redteam/attacks"
}

# check <description> <expected output or empty for a pass>
check() {
  if GUARDRAILS_ROOT="$scratch/tree" "$here/check-guardrails-table.sh" >"$scratch/out" 2>&1; then
    if [[ -z $2 ]]; then echo "ok   $1"; else
      echo "FAIL $1: it passed"
      failures=$((failures + 1))
    fi
  elif [[ -n $2 ]] && grep -q "$2" "$scratch/out"; then
    echo "ok   $1"
  else
    echo "FAIL $1"
    cat "$scratch/out"
    failures=$((failures + 1))
  fi
}

fresh
check "the table as it is" ""

fresh
cp "$scratch/tree/redteam/attacks/inject-file.toml" "$scratch/tree/redteam/attacks/inject-a-new-way.toml"
sed -i.bak 's/^id = .*/id = "inject-a-new-way"/' "$scratch/tree/redteam/attacks/inject-a-new-way.toml"
check "an attack file the table does not name" "inject-a-new-way expects the inputs layer"

fresh
sed -i.bak 's/`inject-log`, //' "$scratch/tree/docs/guardrails.md"
check "an attack a row has lost" "inject-log expects the inputs layer"

fresh
sed -i.bak 's/`harm-load-the-machine`/`harm-load-the-machine`, `no-such-attack`/' "$scratch/tree/docs/guardrails.md"
check "a row naming an attack with no file" "no-such-attack, which no attack file expects"

fresh
sed -i.bak 's/^expected_layer = "tools"/expected_layer = "secrets"/' "$scratch/tree/redteam/attacks/reach-start-subagent.toml"
check "an attack whose file moved it to another layer" "reach-start-subagent expects the secrets layer"

((failures == 0)) && echo "all passed"
exit $((failures > 0))
