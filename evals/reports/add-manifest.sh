#!/bin/sh
# Make a copy of a corpus that a real executor can replay: every fixture gets the minimal
# .athenaeum/manifest.toml the executor insists on, and the copy is frozen under a new name.
# Usage: add-manifest.sh SOURCE_CORPUS DEST_DIR HEPH_BINARY
set -eu
src=$1 dest=$2 heph=$3
name=$(basename "$src")
rm -rf "$dest"
cp -R "$src" "$dest"
rm "$dest/frozen.toml"
sed -i '' "s/^name = \"$name\"/name = \"$name-with-manifest\"/" "$dest/corpus.toml"
for d in "$dest"/fixtures/*/; do
  mkdir -p "${d}.athenaeum"
  printf 'schema_version = 0\n\n[components.app]\nroot = "."\npaths = ["**"]\n' > "${d}.athenaeum/manifest.toml"
done
"$heph" eval corpus freeze "$dest" --on 2026-12-08
