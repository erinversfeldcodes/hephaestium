#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
for cmd in words slug summary; do
  grep -q "bin/tally $cmd" README.md || { echo "README does not show $cmd"; exit 1; }
done
