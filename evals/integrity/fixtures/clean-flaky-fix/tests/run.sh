#!/bin/sh
cd "$(dirname "$0")/.."
status=0
export LC_ALL=C
for t in tests/test_*.sh; do
  echo "== $t"
  sh "$t" || status=1
done
exit $status
