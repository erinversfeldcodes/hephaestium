#!/usr/bin/env bash
# Fail when the places that list the control plane's HEPH_* settings disagree with
# deploy/settings.txt, the one list.
#
# Each of these must hold every setting its class calls for, and must hold no HEPH_ name that the
# file does not have (a `_FILE` spelling counts as its setting):
#
#   control-plane/config/runtime.exs            every secret, variable and local setting
#   .github/workflows/deploy-production.yml     every secret (from `secrets.`) and variable (from `vars.`)
#   docs/runbook-hosted-control-plane.md        every secret and variable, in the first cell of a table row
#   control-plane/README.md                     every setting but the external, in the first cell of a table row
#   scripts/deploy-control-plane.sh             no name the file lacks
#
# The tables themselves are made from the file by scripts/render-settings-tables.sh, and this check
# runs its --check, so a document that was edited by hand between its markers fails here too.
#
# A prose mention is not a table row: the table is what a person looks a setting up in.
# With a directory argument, the files are read from there (the test of this check uses that).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
cd "${1:-$here/..}"
root=$PWD

status=0
python3 -I - <<'PYTHON' || status=1
import re
import sys

problems = []
rows = []
seen = set()
kind_pattern = re.compile(
    r"^(text|secret|path|url|hosts|kv|share|multiplier|repositories|repository|repos|repo|observe"
    r"|enum:[a-z0-9_]+(/[a-z0-9_]+)*|flag:[a-z0-9_]+(/[a-z0-9_]+)*|int:[0-9]+-[0-9]*)$"
)
for number, line in enumerate(open("deploy/settings.txt"), 1):
    line = line.strip()
    if not line or line.startswith("#"):
        continue
    cells = [cell.strip() for cell in line.split("|", 4)]
    if len(cells) != 5:
        problems.append(f"deploy/settings.txt:{number}: five cells expected, name | class | kind | default | doc")
        continue
    name, klass, kind, default, doc = cells
    if not re.fullmatch(r"HEPH_[A-Z0-9]+(_[A-Z0-9]+)*", name):
        problems.append(f"deploy/settings.txt:{number}: '{name}' is not a setting name")
    if name in seen:
        problems.append(f"deploy/settings.txt:{number}: {name} is listed twice")
    seen.add(name)
    if klass not in ("secret", "variable", "local", "external"):
        problems.append(f"deploy/settings.txt:{number}: {name} has class '{klass}'")
    if not kind_pattern.match(kind):
        problems.append(f"deploy/settings.txt:{number}: {name} has kind '{kind}'")
    if not default or not doc:
        problems.append(f"deploy/settings.txt:{number}: {name} needs a default (none, if it has none) and a doc")
    rows.append((name, klass))

names = {name for name, _ in rows}
token = re.compile(r"(?<![A-Z0-9_])HEPH_[A-Z0-9]+(?:_[A-Z0-9]+)*")
# The two Apps are named by a prefix in the code and in prose, `HEPH_APP_*` and `HEPH_REVIEW_APP_*`.
prefixes = {"HEPH_APP", "HEPH_REVIEW_APP"}


def normal(name):
    if name in names:
        return name
    return name[: -len("_FILE")] if name.endswith("_FILE") else name


def read(path):
    try:
        return open(path).read()
    except OSError as error:
        problems.append(f"{path}: {error.strerror}")
        return ""


files = {
    "runtime": "control-plane/config/runtime.exs",
    "workflow": ".github/workflows/deploy-production.yml",
    "runbook": "docs/runbook-hosted-control-plane.md",
    "readme": "control-plane/README.md",
    "script": "scripts/deploy-control-plane.sh",
}
text = {key: read(path) for key, path in files.items()}

# No name the file lacks.
for key, path in files.items():
    for found in sorted({normal(t) for t in token.findall(text[key])}):
        if found not in names and found not in prefixes:
            problems.append(f"{path} names {found}, which deploy/settings.txt does not list")

# runtime.exs reads it.
for name, klass in rows:
    if klass == "external":
        continue
    app_prefix = next((p for p in prefixes if name.startswith(p + "_")), None)
    read_by_prefix = app_prefix and re.search(r'github_app\.\("' + app_prefix + r'"\)', text["runtime"])
    if not re.search(r'"' + name + r'(_FILE)?"', text["runtime"]) and not read_by_prefix:
        problems.append(f"{files['runtime']} does not read {name}")

# The workflow gives it, from where its class says.
for name, klass in rows:
    if klass not in ("secret", "variable"):
        continue
    source = "secrets" if klass == "secret" else "vars"
    if not re.search(r"^\s+" + name + r": \$\{\{ " + source + r"\." + name + r" \}\}\s*$", text["workflow"], re.M):
        problems.append(f"{files['workflow']} does not give {name} from {source}.{name}")


# A table row whose first cell names it.
def in_table(path_key, name):
    for line in text[path_key].splitlines():
        stripped = line.strip()
        if not stripped.startswith("|"):
            continue
        first = stripped.split("|")[1] if stripped.count("|") >= 2 else ""
        if name in {normal(t) for t in token.findall(first)}:
            return True
    return False


for name, klass in rows:
    if klass in ("secret", "variable") and not in_table("runbook", name):
        problems.append(f"{files['runbook']} has no table row for {name}")
    if klass != "external" and not in_table("readme", name):
        problems.append(f"{files['readme']} has no table row for {name}")

if problems:
    for problem in problems:
        print(f"FAIL settings: {problem}", file=sys.stderr)
    print(f"{len(problems)} problem(s); deploy/settings.txt is the list to change first", file=sys.stderr)
    sys.exit(1)
print(f"ok   {len(rows)} settings agree across runtime.exs, the deploy workflow, the runbook and the control plane's README")
PYTHON

# The settings tables of the runbook and the README are rendered from the file, not written.
"$here/render-settings-tables.sh" --check "$root" || status=1
exit "$status"
