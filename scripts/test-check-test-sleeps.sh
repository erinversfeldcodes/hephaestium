#!/usr/bin/env bash
# The check of fixed sleeps in tests, against the repository's own allow-list and against scratch
# trees with one fault planted in each. It shows the check passes what the repository has and
# refuses a new sleep, a second use of a listed one, a listed use that is gone, and an entry with
# no reason; it reads text, so it shows what the tests say and not how they behave under load.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
check="$here/scripts/check-test-sleeps.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

pass() { echo "ok   $1"; }
fail() { echo "FAIL $1" >&2; failures=$((failures + 1)); }

# A tree with one Rust test and one Elixir test that each sleep once, and a list that names both.
tree() {
  local name=$1
  mkdir -p "$scratch/$name/crates/x/tests" "$scratch/$name/control-plane/test" "$scratch/$name/scripts"
  printf 'fn t() {\n    while !ready() {\n        std::thread::sleep(Duration::from_millis(50));\n    }\n}\n' >"$scratch/$name/crates/x/tests/a.rs"
  printf 'defmodule BTest do\n  def wait, do: Process.sleep(10)\nend\n' >"$scratch/$name/control-plane/test/b_test.exs"
  printf 'crates/x/tests/a.rs\tstd::thread::sleep(Duration::from_millis(50));\t1\tthe pause between looks\ncontrol-plane/test/b_test.exs\tdef wait, do: Process.sleep(10)\t1\tthe pause between looks\n' >"$scratch/$name/scripts/test-sleeps-allowed.txt"
  printf '%s\n' "$scratch/$name"
}

# holds <description> <root>: the check passes.
holds() {
  if "$check" --root "$2" --allow "$2/scripts/test-sleeps-allowed.txt" >"$scratch/out" 2>&1; then pass "$1"; else fail "$1: $(cat "$scratch/out")"; fi
}
# refuses <description> <message> <root>: the check fails, saying the message.
refuses() {
  if "$check" --root "$3" --allow "$3/scripts/test-sleeps-allowed.txt" >"$scratch/out" 2>&1; then
    fail "$1: it passed"
  elif grep -qF -- "$2" "$scratch/out"; then
    pass "$1"
  else
    fail "$1: it failed without saying '$2': $(cat "$scratch/out")"
  fi
}

if "$check" >"$scratch/out" 2>&1; then pass "the repository's tests sleep only where the list says"; else fail "the repository's tests: $(cat "$scratch/out")"; fi

root=$(tree clean)
holds "a tree whose sleeps are all listed passes" "$root"

root=$(tree rust-new)
printf 'fn u() {\n    std::thread::sleep(Duration::from_secs(2));\n    assert!(done());\n}\n' >"$root/crates/x/tests/c.rs"
refuses "a new fixed sleep in a Rust test is refused" "does not name it: std::thread::sleep(Duration::from_secs(2));" "$root"

root=$(tree elixir-new)
printf 'defmodule CTest do\n  test "x" do\n    Process.sleep(500)\n    assert done()\n  end\nend\n' >"$root/control-plane/test/c_test.exs"
refuses "a new fixed sleep in an Elixir test is refused" "does not name it: Process.sleep(500)" "$root"

root=$(tree twice)
printf '        std::thread::sleep(Duration::from_millis(50));\n' >>"$root/crates/x/tests/a.rs"
refuses "a second use of a line the list names once is refused" "has 2 of 'std::thread::sleep(Duration::from_millis(50));' and the allow-list names 1" "$root"

root=$(tree gone)
printf 'fn t() {}\n' >"$root/crates/x/tests/a.rs"
refuses "an entry whose sleep is gone is refused, so the list shrinks" "shrink the list" "$root"

root=$(tree no-reason)
printf 'crates/x/tests/a.rs\tstd::thread::sleep(Duration::from_millis(50));\t1\t\n' >"$root/scripts/test-sleeps-allowed.txt"
refuses "an entry with no reason is refused" "has no reason" "$root"

((failures == 0)) || { echo "test-check-test-sleeps: $failures failure(s)" >&2; exit 1; }
echo "test-check-test-sleeps: every case held"
