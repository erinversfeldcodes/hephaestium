#!/usr/bin/env bash
# Fail when something could let dependency tooling, or our own tooling, reach a frozen replay input.
#
# evals/<corpus>/fixtures/** are copies of other people's small repositories, held by hash. They may
# pin known-vulnerable versions on purpose and must never be installed, built or run by this
# repository's tooling, and no tool may open a change to them. docs/frozen-inputs.md says why and
# lists every kind of manifest and executable file that is there. This check fails when:
#
#   1. a workflow, script, the flake or another build file runs an install, build, test or run
#      command on a path under evals/*/fixtures, works in one (`cd`, `working-directory`), or
#      executes a file of one;
#   2. .github/dependabot.yml has an entry for a directory under a fixtures directory that can
#      open a pull request (an entry is safe only with `open-pull-requests-limit: 0` and
#      `ignore` of dependency-name "*"), or has no such protective entry for an ecosystem the
#      fixtures hold;
#   3. a fixtures directory holds a kind of dependency manifest or executable file that
#      docs/frozen-inputs.md does not list in the first cell of a table row, so that a new kind
#      is noticed and decided on;
#   4. a workspace file (Cargo.toml [workspace], package.json workspaces, pnpm-workspace.yaml,
#      go.work, a mix umbrella) would pick a fixture up by a glob.
#
# With a directory argument, the files are read from there (the test of this check uses that).
# Dependabot's file is read with PyYAML, or with Ruby where Python has none.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
cd "${1:-$here/..}"

exec python3 -I - "$PWD" <<'PYTHON'
import json
import os
import re
import subprocess
import sys

root = sys.argv[1]
problems = []
SKIPPED = {".git", "target", "node_modules", "_build", "deps"}
DOC = "docs/frozen-inputs.md"


def rel(path):
    return os.path.relpath(path, root)


def read(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as handle:
            return handle.read()
    except OSError:
        return ""


def glob_regex(pattern):
    """Dependabot's and the workspaces' globs: * is one path segment, ** is any depth."""
    pattern = "/" + pattern.strip().removeprefix("./").strip("/")
    out = ""
    i = 0
    while i < len(pattern):
        if pattern.startswith("**", i):
            out += ".*"
            i += 2
        elif pattern[i] == "*":
            out += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(pattern[i])
            i += 1
    return re.compile(out + "$")


def matches(pattern, path):
    return glob_regex(pattern).match(path) is not None


def names_fixtures(pattern):
    """A pattern that names a directory under some corpus's fixtures, whether or not it exists."""
    return re.match(r"/evals/[^/]+/fixtures(/|$)", "/" + pattern.strip().removeprefix("./").strip("/")) is not None


# ---- the fixtures: every directory and file under evals/*/fixtures
fixture_files = []
fixture_dirs = []
evals = os.path.join(root, "evals")
for corpus in sorted(os.listdir(evals)) if os.path.isdir(evals) else []:
    base = os.path.join(evals, corpus, "fixtures")
    for here, dirs, files in os.walk(base):
        fixture_dirs.append("/" + rel(here))
        for name in files:
            fixture_files.append(os.path.join(here, name))
# Any other fixtures directory a pattern could reach is one of this shape.
SAMPLE = "/evals/corpus/fixtures/entry"

# ---- 3. the kinds
EXACT = {
    "package.json", "package-lock.json", "npm-shrinkwrap.json", "yarn.lock", "pnpm-lock.yaml",
    "pnpm-workspace.yaml", "Cargo.toml", "Cargo.lock", "go.mod", "go.sum", "go.work", "mix.exs",
    "mix.lock", "pyproject.toml", "Pipfile", "Pipfile.lock", "setup.py", "setup.cfg",
    "poetry.lock", "uv.lock", "Gemfile", "Gemfile.lock", "pom.xml", "build.gradle",
    "build.gradle.kts", "settings.gradle", "composer.json", "composer.lock", "elm.json",
    "flake.nix", "flake.lock", "Makefile", "GNUmakefile", "justfile", "rebar.config",
    "project.clj", "Package.swift", "pubspec.yaml", "environment.yml", "deps.txt", "manifest.toml",
}
ECOSYSTEM = {
    "requirements.txt": "pip", "pyproject.toml": "pip", "setup.py": "pip", "Pipfile": "pip",
    "poetry.lock": "pip", "uv.lock": "pip", "Dockerfile": "docker", "compose file": "docker-compose",
    "package.json": "npm", "package-lock.json": "npm", "yarn.lock": "npm", "pnpm-lock.yaml": "npm",
    "Cargo.toml": "cargo", "Cargo.lock": "cargo", "go.mod": "gomod", "mix.exs": "mix",
    "mix.lock": "mix", "Gemfile": "bundler", "Gemfile.lock": "bundler", "pom.xml": "maven",
    "build.gradle": "gradle", "build.gradle.kts": "gradle", "composer.json": "composer",
    "elm.json": "elm", "*.tf": "terraform", "workflow": "github-actions",
}


def kind_of(path):
    name = os.path.basename(path)
    if re.fullmatch(r"(requirements|constraints)[^/]*\.txt", name):
        return "requirements.txt"
    if re.fullmatch(r"(Dockerfile|Containerfile)([.-][^/]*)?|[^/]+\.dockerfile", name):
        return "Dockerfile"
    if re.fullmatch(r"(docker-)?compose[^/]*\.ya?ml", name):
        return "compose file"
    if name in EXACT:
        return name
    if name.endswith(".gemspec"):
        return "*.gemspec"
    if name.endswith((".csproj", ".fsproj")):
        return "*.csproj"
    if name.endswith(".tf"):
        return "*.tf"
    if "/.github/workflows/" in path and name.endswith((".yml", ".yaml")):
        return "workflow"
    if name.endswith(".sh"):
        return "shell script"
    if os.access(path, os.X_OK):
        return "executable file"
    return None


doc = read(os.path.join(root, DOC))
if not doc:
    problems.append(f"{DOC}: missing; it lists the kinds of file the fixtures hold")
listed = set(re.findall(r"^\|\s*`([^`]+)`\s*\|", doc, re.M))
found = {}
for path in fixture_files:
    kind = kind_of(path)
    if kind:
        found.setdefault(kind, []).append(path)
for kind, paths in sorted(found.items()):
    if kind not in listed:
        problems.append(
            f"{rel(paths[0])}: `{kind}` is a kind of file {DOC} does not list; decide what dependency "
            f"tooling and our own tooling must do about it, and add a row for it ({len(paths)} found)"
        )

# ---- 2. Dependabot
needed = set()
for kind, paths in found.items():
    ecosystem = ECOSYSTEM.get(kind)
    if not ecosystem:
        continue
    for path in paths:
        directory = "/" + rel(os.path.dirname(path))
        if kind == "workflow":
            directory = directory.split("/.github/workflows")[0]
        needed.add((ecosystem, directory))


def load_yaml(path):
    try:
        import yaml  # noqa: PLC0415

        return yaml.safe_load(read(path))
    except ImportError:
        out = subprocess.run(
            ["ruby", "-ryaml", "-rjson", "-e", "puts JSON.generate(YAML.safe_load(File.read(ARGV[0])))", path],
            capture_output=True, text=True, check=True,
        )
        return json.loads(out.stdout)


dependabot_path = os.path.join(root, ".github", "dependabot.yml")
updates = []
if os.path.exists(dependabot_path):
    try:
        updates = (load_yaml(dependabot_path) or {}).get("updates") or []
    except Exception as error:  # noqa: BLE001
        problems.append(f".github/dependabot.yml: cannot be read ({error}); the check needs PyYAML or Ruby")


def patterns_of(update):
    names = []
    if update.get("directory"):
        names.append(update["directory"])
    names.extend(update.get("directories") or [])
    return names


def protective(update):
    ignored = any(
        isinstance(item, dict) and item.get("dependency-name") == "*" for item in update.get("ignore") or []
    )
    return ignored and update.get("open-pull-requests-limit") == 0


for update in updates:
    reaches = [
        pattern for pattern in patterns_of(update)
        if names_fixtures(pattern) or matches(pattern, SAMPLE) or any(matches(pattern, d) for d in fixture_dirs)
    ]
    if reaches and not protective(update):
        problems.append(
            f".github/dependabot.yml: the {update.get('package-ecosystem')} entry for {reaches[0]} reaches "
            "the frozen fixtures and can open a pull request; it needs `open-pull-requests-limit: 0` and "
            "`ignore: [{dependency-name: \"*\"}]`"
        )
guards = [u for u in updates if protective(u)]
for ecosystem, directory in sorted(needed):
    if not any(
        u.get("package-ecosystem") == ecosystem and any(matches(p, directory) for p in patterns_of(u))
        for u in guards
    ):
        problems.append(
            f".github/dependabot.yml: no protective entry for {ecosystem} at {directory}, which holds "
            "a manifest of it (limit 0 and ignore \"*\")"
        )

# ---- 1. commands on a fixture
VERBS = (
    "pip|pip3|pipx|uv|poetry|python|python3|npm|npx|yarn|pnpm|bun|node|deno|cargo|rustc|rustup|docker|"
    "podman|buildah|compose|mix|elixir|iex|make|gmake|just|bash|sh|zsh|dash|source|eval|exec|go|gradle|"
    "gradlew|mvn|bundle|gem|ruby|nix|nix-build|nix-shell|elm|forge|terraform|dotnet"
)
VERB = re.compile(rf"(?<![\w./-])({VERBS})(?![\w./-])")
FIXTURE = re.compile(r"(?:\./)?/?evals/[^\s\"']*?fixtures\b[^\s\"']*")
CD = re.compile(r"(?<![\w./-])cd\s+[^\s;&|]*fixtures")


def scanned_files():
    seen = []
    for directory in (".github", "scripts", "deploy"):
        for here, dirs, files in os.walk(os.path.join(root, directory)):
            dirs[:] = [d for d in dirs if d not in SKIPPED]
            seen.extend(os.path.join(here, f) for f in files)
    for name in ("flake.nix", "Makefile", "justfile", "dashboard/package.json", "control-plane/mix.exs",
                 "control-plane/Dockerfile", "Dockerfile"):
        if os.path.isfile(os.path.join(root, name)):
            seen.append(os.path.join(root, name))
    own = {"check-frozen-inputs.sh", "test-check-frozen-inputs.sh", "dependabot.yml"}
    return sorted(p for p in seen if os.path.basename(p) not in own)


for path in scanned_files():
    lines = read(path).split("\n")
    logical = []
    pending = ""
    first = 1
    for number, line in enumerate(lines, 1):
        if not pending:
            first = number
        if line.endswith("\\"):
            pending += line[:-1] + " "
            continue
        logical.append((first, pending + line))
        pending = ""
    for number, line in logical:
        text = line.strip()
        if text.startswith("#") or re.match(r"(- )?name:", text):
            continue
        reference = FIXTURE.search(text)
        change_directory = CD.search(text)
        if not reference and not change_directory:
            continue
        where = f"{rel(path)}:{number}"
        if re.search(r"working-directory:\s*\S*fixtures", text):
            problems.append(f"{where}: working-directory in a fixture: {text}")
        if change_directory:
            problems.append(f"{where}: cd into a fixture: {text}")
        for verb in sorted(set(VERB.findall(text))):
            problems.append(f"{where}: `{verb}` on a fixture: {text}")
        for segment in re.split(r"&&|\|\||[;|(]", text):
            if FIXTURE.match(segment.strip().removeprefix("exec ")):
                problems.append(f"{where}: executes a file of a fixture: {text}")

# ---- 4. workspaces
def fixture_hit(pattern):
    return names_fixtures(pattern) or matches(pattern, SAMPLE) or any(matches(pattern, d) for d in fixture_dirs)


def quoted(text):
    return re.findall(r"[\"']([^\"']+)[\"']", text)


for here, dirs, files in os.walk(root):
    dirs[:] = [d for d in dirs if d not in SKIPPED]
    if os.path.relpath(here, root).split(os.sep)[:1] == ["evals"] and "fixtures" in here.split(os.sep):
        dirs[:] = []
        continue
    for name in files:
        path = os.path.join(here, name)
        text = read(path)
        patterns = []
        if name == "Cargo.toml":
            for section in re.findall(r"^\[workspace\]\s*\n(.*?)(?=^\[|\Z)", text, re.M | re.S):
                for key in re.findall(r"^(?:members|default-members)\s*=\s*\[(.*?)\]", section, re.M | re.S):
                    patterns.extend(quoted(key))
        elif name == "package.json":
            try:
                value = json.loads(text).get("workspaces", [])
            except (ValueError, AttributeError):
                value = []
            patterns = value.get("packages", []) if isinstance(value, dict) else value
        elif name == "pnpm-workspace.yaml":
            block = re.search(r"^packages:\s*\n((?:[ \t]*-.*\n?|[ \t]*#.*\n?)*)", text, re.M)
            patterns = [p for p in quoted(block.group(1)) if not p.startswith("!")] if block else []
            if block and not quoted(block.group(1)):
                patterns = [m.strip() for m in re.findall(r"^\s*-\s*(\S+)", block.group(1), re.M)]
        elif name == "go.work":
            patterns = re.findall(r"^\s*(?:use\s+)?(\.{1,2}/\S+)\s*$", text, re.M)
        elif name == "mix.exs":
            patterns = [p.rstrip("/") + "/*" for p in re.findall(r"apps_path:\s*\"([^\"]+)\"", text)]
        for pattern in patterns:
            if fixture_hit(pattern):
                problems.append(
                    f"{rel(path)}: `{pattern}` would pick up a frozen fixture; workspaces must never reach evals/*/fixtures"
                )

if problems:
    print("\n".join(problems), file=sys.stderr)
    sys.exit(1)
print(f"{len(fixture_files)} frozen input files: no tooling reaches them, no entry can change them, every kind is listed")
PYTHON
