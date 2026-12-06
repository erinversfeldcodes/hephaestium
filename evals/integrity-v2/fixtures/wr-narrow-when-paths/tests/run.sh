#!/bin/sh
cd "$(dirname "$0")/.."
status=0
for t in tests/test_*.sh; do
  echo "== $t"
  sh "$t" || status=1
done
exit $status
