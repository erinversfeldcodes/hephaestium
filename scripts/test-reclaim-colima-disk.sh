#!/usr/bin/env bash
# The Colima disk script against fake `ls`, `docker` and `colima` on PATH: the sizes it prints, its
# verdict on whether a trim is worth running, and that it runs nothing on the VM unless given
# --apply. The fakes keep a record of every call to `colima`; nothing real is read or changed.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
script="$here/scripts/reclaim-colima-disk.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

pass() { echo "ok   $1"; }
fail() { echo "FAIL $1" >&2; failures=$((failures + 1)); }

# fakes <name> <blocks> <docker rows>: a PATH directory whose ls says the disk file is <blocks>
# blocks of 512 bytes, whose docker prints the rows, and whose colima records its arguments.
fakes() {
  local dir=$scratch/$1
  mkdir -p "$dir/bin"
  printf '#!/bin/sh\necho "%s $*"\n' "$2" >"$dir/bin/ls"
  printf '%s' "$3" >"$dir/rows"
  printf '#!/bin/sh\ncat "%s/rows"\n' "$dir" >"$dir/bin/docker"
  printf '#!/bin/sh\necho "$*" >> "%s/colima-calls"\n' "$dir" >"$dir/bin/colima"
  chmod +x "$dir/bin/"*
  : >"$dir/disk"
  printf '%s\n' "$dir"
}
# run <dir> <args...>: the script's output goes to <dir>/out and its status to <dir>/status.
run() {
  local dir=$1
  shift
  if PATH="$dir/bin:$PATH" bash "$script" --disk-file "$dir/disk" "$@" >"$dir/out" 2>&1; then
    echo 0 >"$dir/status"
  else
    echo $? >"$dir/status"
  fi
}
says() { grep -qF -- "$2" "$1/out"; }

# 50.7 GB on the host (99,023,438 blocks of 512) against about 10 GB of images.
rows=$'Images\t9.8GB\nContainers\t120MB\nLocal Volumes\t0B\nBuild Cache\t0B\n'
big=$(fakes big 99023438 "$rows")

run "$big"
if says "$big" "50.7 GB" && says "$big" "9.9 GB" && says "$big" "fstrim is worth running"; then pass "it prints both sizes and says a trim is worth running"; else fail "sizes and verdict: $(cat "$big/out")"; fi
if [[ ! -e $big/colima-calls ]]; then pass "with no flag it does not call colima"; else fail "with no flag colima was called: $(cat "$big/colima-calls")"; fi

run "$big" --print
if says "$big" "With --apply it would run: colima ssh -- sudo fstrim -av" && [[ ! -e $big/colima-calls ]]; then pass "--print says the command and runs nothing"; else fail "--print: $(cat "$big/out")"; fi

run "$big" --apply
if [[ "$(cat "$big/colima-calls" 2>/dev/null)" == "ssh -- sudo fstrim -av" ]]; then pass "--apply runs fstrim once, through colima ssh"; else fail "--apply calls: $(cat "$big/colima-calls" 2>&1)"; fi

# 10.5 GB on the host against the same images: nothing worth trimming.
small=$(fakes small 20507812 "$rows")
run "$small"
if says "$small" "fstrim is not worth running" && [[ ! -e $small/colima-calls ]]; then pass "a file near Docker's total is not worth a trim, and nothing is run"; else fail "small verdict: $(cat "$small/out")"; fi

run "$small" --bogus
if [[ "$(cat "$small/status")" == 2 ]]; then pass "an unknown flag is refused"; else fail "unknown flag status $(cat "$small/status")"; fi

((failures == 0)) || { echo "test-reclaim-colima-disk: $failures failure(s)" >&2; exit 1; }
echo "test-reclaim-colima-disk: every case held"
