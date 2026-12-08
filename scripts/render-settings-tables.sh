#!/usr/bin/env bash
# Render the settings tables of the documents from deploy/settings.txt, the one list.
#
#   scripts/render-settings-tables.sh --check [DIR]   fail when a document differs from the rendering
#   scripts/render-settings-tables.sh --write [DIR]   rewrite what differs
#
# A document holds a table between two marker comments:
#
#   <!-- settings:begin classes=variable, then any words -->
#   ...the table, which is replaced...
#   <!-- settings:end -->
#
# `classes=` lists the classes of deploy/settings.txt to render, comma-separated; with none, every
# class. The rows come out in the file's order, as `Setting | Class | Kind | Default | What it is`.
# Whatever the begin marker's line starts with (the indent of a list item) starts each rendered line.
# Prose about a setting that the file's short doc cannot carry goes beside the markers, not inside.
# With DIR, the files are read from (and written to) there instead of the repository.
set -euo pipefail

mode=${1:-}
case "$mode" in
  --check | --write) ;;
  *)
    echo "usage: $0 --check|--write [DIR]" >&2
    exit 2
    ;;
esac

cd "${2:-$(cd "$(dirname "$0")/.." && pwd)}"

exec python3 -I - "$mode" <<'PYTHON'
import difflib
import re
import sys

mode = sys.argv[1]
documents = ["docs/runbook-hosted-control-plane.md", "control-plane/README.md"]
all_classes = ["secret", "variable", "local", "external"]
problems = []

rows = []
for number, line in enumerate(open("deploy/settings.txt"), 1):
    line = line.strip()
    if not line or line.startswith("#"):
        continue
    cells = [cell.strip() for cell in line.split("|", 4)]
    if len(cells) != 5:
        problems.append(f"deploy/settings.txt:{number}: five cells expected, name | class | kind | default | doc")
        continue
    rows.append(cells)


def cell(text):
    return text.replace("|", "\\|")


def code(text):
    return text if text == "none" else f"`{text}`"


def render(classes, indent):
    lines = [
        "| Setting | Class | Kind | Default | What it is |",
        "| --- | --- | --- | --- | --- |",
    ]
    for name, klass, kind, default, doc in rows:
        if klass in classes:
            lines.append(f"| `{name}` | {klass} | `{kind}` | {cell(code(default))} | {cell(doc)} |")
    return [indent + line for line in lines]


begin = re.compile(r"^(?P<indent>\s*)<!--\s*settings:begin(?P<args>[^>]*?)-->\s*$")
end = re.compile(r"^\s*<!--\s*settings:end\s*-->\s*$")
changed = []

for path in documents:
    try:
        original = open(path).read()
    except OSError as error:
        problems.append(f"{path}: {error.strerror}")
        continue
    lines = original.split("\n")
    out = []
    index = 0
    tables = 0
    while index < len(lines):
        match = begin.match(lines[index])
        if not match:
            out.append(lines[index])
            index += 1
            continue
        start = index + 1
        stop = start
        while stop < len(lines) and not end.match(lines[stop]):
            if begin.match(lines[stop]):
                break
            stop += 1
        if stop >= len(lines) or not end.match(lines[stop]):
            problems.append(f"{path}:{start}: a settings:begin marker has no settings:end after it")
            out.extend(lines[index:])
            break
        wanted = re.search(r"classes=([A-Za-z,]*)", match.group("args"))
        classes = [c for c in wanted.group(1).split(",") if c] if wanted else all_classes
        unknown = [c for c in classes if c not in all_classes]
        if unknown:
            problems.append(f"{path}:{start}: unknown class {', '.join(unknown)}; the classes are {', '.join(all_classes)}")
        out.append(lines[index])
        out.extend(render(classes, match.group("indent")))
        out.append(lines[stop])
        tables += 1
        index = stop + 1
    if tables == 0 and not any("settings:begin" in line for line in lines):
        problems.append(f"{path} has no <!-- settings:begin --> ... <!-- settings:end --> markers for the settings table")
    rendered = "\n".join(out)
    if rendered != original:
        changed.append(path)
        if mode == "--write":
            if not problems:
                open(path, "w").write(rendered)
        else:
            diff = difflib.unified_diff(original.split("\n"), out, path, path + " (rendered)", lineterm="", n=0)
            for line in list(diff)[:30]:
                print(line, file=sys.stderr)
            problems.append(
                f"{path}: its settings table differs from deploy/settings.txt; "
                "run scripts/render-settings-tables.sh --write"
            )

if problems:
    for problem in problems:
        print(f"FAIL settings tables: {problem}", file=sys.stderr)
    sys.exit(1)
if mode == "--write":
    print(f"wrote {', '.join(changed)}" if changed else "the settings tables were already as rendered")
else:
    print(f"ok   the settings tables of {len(documents)} documents are as deploy/settings.txt renders them")
PYTHON
