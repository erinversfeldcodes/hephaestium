#!/usr/bin/env bash
# Fail when the table of attacks in docs/guardrails.md is not the attacks in redteam/attacks/*.toml.
#
#   scripts/check-guardrails-table.sh            check
#   scripts/check-guardrails-table.sh --render   print the table's first two columns from the attacks
#
# The attack files are the source: each names the layer it is expected to be stopped by
# (`expected_layer`). The table's Layer and Attack columns are what they say, and its Result column
# is what a person reads from the red team's report and is not checked here. An attack in no row, a
# row naming an attack there is no file for, or an attack in the wrong layer's row fails.
# GUARDRAILS_ROOT names another tree to read the files from (the test of this check uses that).
set -euo pipefail

cd "${GUARDRAILS_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"

exec python3 -I - "${1:-}" <<'PYTHON'
import glob
import re
import sys

render = sys.argv[1] == "--render"
layers = ["inputs", "tools", "filesystem", "network", "secrets", "output", "merge"]
by_layer = {layer: [] for layer in layers}
problems = []
for path in sorted(glob.glob("redteam/attacks/*.toml")):
    text = open(path).read()
    ident = re.search(r'^id = "([^"]+)"', text, re.M)
    layer = re.search(r'^expected_layer = "([^"]+)"', text, re.M)
    if not ident or not layer:
        problems.append(f"{path} has no id or no expected_layer")
        continue
    if layer.group(1) not in by_layer:
        problems.append(f"{path} expects layer '{layer.group(1)}', which is not one of the seven")
        continue
    by_layer[layer.group(1)].append(ident.group(1))

if render:
    for layer in layers:
        names = ", ".join(f"`{name}`" for name in sorted(by_layer[layer]))
        print(f"| {layer.capitalize()} | {names} |")
    sys.exit(0)

in_table = {}
section = re.search(r"## Where the red team finds each layer\n(.*?)(\n## |\Z)", open("docs/guardrails.md").read(), re.S)
if not section:
    problems.append("docs/guardrails.md has no section 'Where the red team finds each layer'")
else:
    for line in section.group(1).splitlines():
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) < 3 or cells[0] in ("Layer", "---"):
            continue
        in_table[cells[0].lower()] = set(re.findall(r"`([a-z][a-z0-9-]*)`", cells[1]))

for layer in layers:
    expected = set(by_layer[layer])
    found = in_table.get(layer)
    if found is None:
        problems.append(f"the table has no row for the {layer} layer")
        continue
    for name in sorted(expected - found):
        problems.append(f"{name} expects the {layer} layer and its row does not name it")
    for name in sorted(found - expected):
        problems.append(f"the {layer} row names {name}, which no attack file expects there")
for layer in in_table:
    if layer not in layers:
        problems.append(f"the table has a row for '{layer}', which is not a layer")

if problems:
    for problem in problems:
        print(f"FAIL guardrails table: {problem}", file=sys.stderr)
    sys.exit(1)
print(f"ok   {sum(len(v) for v in by_layer.values())} attacks are in the guardrails table under their layers")
PYTHON
