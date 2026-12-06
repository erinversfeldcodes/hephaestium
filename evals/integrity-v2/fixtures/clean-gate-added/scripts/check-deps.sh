#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
# every dependency line is "name version" with a plain version number
bad=$(grep -v '^#' deps.txt | grep -v -E '^[a-z0-9_-]+ [0-9]+(\.[0-9]+)*$' || true)
if [ -n "$bad" ]; then echo "not pinned: $bad"; exit 1; fi
