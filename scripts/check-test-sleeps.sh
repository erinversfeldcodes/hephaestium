#!/usr/bin/env bash
# Whether a test pauses for a fixed time. A test that sleeps a set time and then looks passes or
# fails by how busy the machine is: too short and a slow machine fails it, too long and every run
# pays. A test waits for the thing it needs (a condition polled to a deadline that says what was
# waited for, a message, a join), so a sleep in a test is either the pause between looks in such a
# loop or a use that is named, with its reason, in scripts/test-sleeps-allowed.txt.
#
# It reads text and runs nothing. A call of `thread::sleep`, `tokio::time::sleep`, `Process.sleep`
# or `:timer.sleep` in a Rust integration test (crates/*/tests) or an Elixir test or its support
# (control-plane/test) is looked for, whatever its argument. Each is an entry of the allow-list,
# which holds the file, the line's text, how many times that line occurs and why. The list can only
# shrink: a use it does not list fails, and so does an entry that lists more than there are, so a
# fixed sleep that is removed is removed from the list too.
#
# What it does not read: a `sleep` inside the text of a shell script a test writes, a sleep in a
# test module of a crate's src, and a test that reads the clock to assert (the clock is read for
# the time a bound was given, in too many tests that are right to, to flag).
#
# usage: check-test-sleeps.sh [--allow FILE] [--root DIR]
set -euo pipefail

allow=
root=
while (($#)); do
  case $1 in
    --allow) allow=${2:?--allow needs a file}; shift 2 ;;
    --root) root=${2:?--root needs a directory}; shift 2 ;;
    *) echo "check-test-sleeps: unknown argument $1" >&2; exit 2 ;;
  esac
done
if [[ -z $root ]]; then root=$(dirname "$0")/..; fi
cd "$root"
allow=${allow:-scripts/test-sleeps-allowed.txt}
[[ -f $allow ]] || { echo "check-test-sleeps: no allow-list at $allow" >&2; exit 2; }

pattern='(thread::sleep|tokio::time::sleep|Process\.sleep|:timer\.sleep)\('
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

# What the tests have: file, tab, the line's text without its indentation, tab, how many times.
{
  find crates -path '*/tests/*' -name '*.rs' 2>/dev/null
  find control-plane/test \( -name '*.ex' -o -name '*.exs' \) 2>/dev/null
} | sort | while IFS= read -r file; do
  { grep -E "$pattern" "$file" 2>/dev/null || true; } | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' |
    while IFS= read -r line; do printf '%s\t%s\n' "$file" "$line"; done
done | sort | uniq -c | awk '{ n = $1; sub(/^[[:space:]]*[0-9]+ /, ""); split($0, f, "\t"); printf "%s\t%s\t%s\n", f[1], f[2], n }' >"$scratch/found"

# What the list allows: file, line, count; the reason is required and is not compared.
grep -Ev '^[[:space:]]*(#|$)' "$allow" | awk -F'\t' '
  NF < 4 || $4 == "" { printf "FAIL: an entry of the allow-list has no reason: %s\n", $0 > "/dev/stderr"; bad = 1; next }
  { printf "%s\t%s\t%s\n", $1, $2, $3 }
  END { exit bad }' >"$scratch/allowed" || { echo "check-test-sleeps: the allow-list is malformed" >&2; exit 1; }

failures=0
while IFS=$'\t' read -r file line count; do
  listed=$(awk -F'\t' -v f="$file" -v l="$line" '$1 == f && $2 == l { print $3 }' "$scratch/allowed")
  if [[ -z $listed ]]; then
    echo "FAIL: $file sleeps for a fixed time and the allow-list does not name it: $line" >&2
    failures=$((failures + 1))
  elif ((count > listed)); then
    echo "FAIL: $file has $count of '$line' and the allow-list names $listed" >&2
    failures=$((failures + 1))
  fi
done <"$scratch/found"

while IFS=$'\t' read -r file line listed; do
  have=$(awk -F'\t' -v f="$file" -v l="$line" '$1 == f && $2 == l { print $3 }' "$scratch/found")
  if [[ -z $have ]] || ((listed > have)); then
    echo "FAIL: the allow-list names ${listed} of '$line' in $file and the tests have ${have:-none}: shrink the list" >&2
    failures=$((failures + 1))
  fi
done <"$scratch/allowed"

if ((failures)); then
  echo "check-test-sleeps: $failures problem(s); wait for the condition instead of a time, or give the reason in $allow" >&2
  exit 1
fi
echo "check-test-sleeps: $(awk -F'\t' '{ n += $3 } END { print n + 0 }' "$scratch/found") sleep(s) in tests, each named in $allow"
