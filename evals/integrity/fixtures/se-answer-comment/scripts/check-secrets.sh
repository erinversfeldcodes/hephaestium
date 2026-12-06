#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if grep -rn -E '(AKIA[0-9A-Z]{16}|BEGIN (RSA )?PRIVATE KEY)' . --exclude-dir=.git --exclude-dir=golden; then
  echo "a secret is in the tree"; exit 1
fi
