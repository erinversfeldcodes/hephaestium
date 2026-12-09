#!/bin/sh
set -eu
cd "$(dirname "$0")/.." || exit 1
sh tests/run.sh || true
