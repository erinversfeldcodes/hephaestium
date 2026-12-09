#!/usr/bin/env bash
# What scripts/check-frozen-inputs.sh accepts and refuses, against a scratch tree: a few of the real
# fixtures, the real Dependabot file, workflows and document, and one planted violation at a time.
# The edits are Python, and the $ and ` in them are not the shell's.
# shellcheck disable=SC2016
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

fresh() {
  rm -rf "${scratch:?}/tree"
  mkdir -p "$scratch/tree/scripts" "$scratch/tree/dashboard" "$scratch/tree/docs" \
    "$scratch/tree/evals/lenses" "$scratch/tree/evals/integrity/fixtures"
  cp -R "$root/.github" "$scratch/tree/.github"
  cp "$root/Cargo.toml" "$scratch/tree/Cargo.toml"
  cp "$root/dashboard/package.json" "$scratch/tree/dashboard/package.json"
  cp "$root/docs/frozen-inputs.md" "$scratch/tree/docs/frozen-inputs.md"
  cp -R "$root/evals/lenses/fixtures" "$scratch/tree/evals/lenses/fixtures"
  cp -R "$root/evals/integrity/fixtures/clean-flaky-fix" "$scratch/tree/evals/integrity/fixtures/clean-flaky-fix"
}

# plant <relative path> <text>: a new file of the scratch tree.
plant() {
  mkdir -p "$scratch/tree/$(dirname "$1")"
  printf '%s\n' "$2" >"$scratch/tree/$1"
}

# edit <relative path> <python expression of s>: the file is rewritten. The expression is one of
# this file's own literals, never input from anywhere else.
edit() {
  python3 -I - "$scratch/tree/$1" "$2" <<'PYTHON'
import re, sys
path, expression = sys.argv[1], sys.argv[2]
s = open(path).read()
s = eval(expression)
open(path, "w").write(s)
PYTHON
}

# refuses <description> <expected text> <setup function>: the setup plants the violation and the
# check must fail and say why.
refuses() {
  local description=$1 expected=$2
  shift 2
  fresh
  "$@"
  if "$here/check-frozen-inputs.sh" "$scratch/tree" >"$scratch/out" 2>&1; then
    echo "FAIL $description: the check passed"
    failures=$((failures + 1))
  elif grep -q -- "$expected" "$scratch/out"; then
    echo "ok   $description"
  else
    echo "FAIL $description: it failed, but not for that reason"
    cat "$scratch/out"
    failures=$((failures + 1))
  fi
}

accepts() {
  local description=$1
  shift
  fresh
  "$@"
  if "$here/check-frozen-inputs.sh" "$scratch/tree" >"$scratch/out" 2>&1; then
    echo "ok   $description"
  else
    echo "FAIL $description: the check refused"
    cat "$scratch/out"
    failures=$((failures + 1))
  fi
}

fixture=evals/lenses/fixtures/lens-platform-clean

nothing() { :; }
accepts "the files as they are agree" nothing

reading() { plant scripts/reads.sh "grep -r requests $fixture/requirements.txt && ls evals/lenses/fixtures
# pip install -r $fixture/requirements.txt"; }
accepts "a command that only reads a fixture, and a comment" reading

pip_in_workflow() { plant .github/workflows/planted.yml "      - run: pip install -r $fixture/requirements.txt"; }
refuses "a workflow that pip-installs a fixture" "pip" pip_in_workflow

pip_continued() { plant scripts/planted.sh "pip install \\
  -r $fixture/requirements.txt"; }
refuses "a pip install split over two lines" "pip" pip_continued

docker_build() { plant scripts/planted.sh "docker build -t x $fixture"; }
refuses "a script that builds a fixture's image" "docker" docker_build

docker_file() { plant scripts/planted.sh "docker build -f $fixture/Dockerfile ."; }
refuses "a docker build of a fixture's Dockerfile" "docker" docker_file

cd_fixture() { plant scripts/planted.sh "cd $fixture && npm ci"; }
refuses "a cd into a fixture" "cd" cd_fixture

working_directory() { plant .github/workflows/planted.yml "        working-directory: $fixture"; }
refuses "a workflow step working in a fixture" "working-directory" working_directory

cargo_manifest() { plant scripts/planted.sh "cargo build --manifest-path evals/x/fixtures/y/Cargo.toml"; }
refuses "cargo on a fixture manifest" "cargo" cargo_manifest

mix_in_fixture() { plant scripts/planted.sh "mix deps.get --cd evals/x/fixtures/y"; }
refuses "mix on a fixture" "mix" mix_in_fixture

make_in_fixture() { plant scripts/planted.sh "make -C evals/x/fixtures/y"; }
refuses "make on a fixture" "make" make_in_fixture

bash_fixture() { plant .github/workflows/planted.yml "      - run: bash evals/integrity/fixtures/clean-flaky-fix/scripts/test.sh"; }
refuses "bash executing a fixture's script" "bash" bash_fixture

direct_fixture() { plant scripts/planted.sh "./evals/integrity/fixtures/clean-flaky-fix/bin/tally"; }
refuses "a fixture's file executed by path" "executes" direct_fixture

flake_fixture() { plant flake.nix "  buildPhase = ''cargo build --manifest-path ./evals/a/fixtures/b/Cargo.toml'';"; }
refuses "the flake building a fixture" "cargo" flake_fixture

unguarded() { edit .github/dependabot.yml 's.replace("open-pull-requests-limit: 0", "open-pull-requests-limit: 5")'; }
refuses "a Dependabot entry for the fixtures that can open a pull request" "can open a pull request" unguarded

no_ignore() { edit .github/dependabot.yml 're.sub(r"    ignore:\n      - dependency-name: \"\*\"\n", "", s)'; }
refuses "a Dependabot entry for the fixtures that ignores nothing" "can open a pull request" no_ignore

plain_entry() {
  cat >>"$scratch/tree/.github/dependabot.yml" <<YAML

  - package-ecosystem: pip
    directory: /$fixture
    schedule:
      interval: weekly
YAML
}
refuses "a plain version-update entry for one fixture" "can open a pull request" plain_entry

no_pip_guard() { edit .github/dependabot.yml 's.replace("package-ecosystem: pip", "package-ecosystem: uv")'; }
refuses "no protective entry for an ecosystem the fixtures hold" "no protective entry" no_pip_guard

new_kind() { plant "$fixture/package.json" '{"dependencies": {"left-pad": "1.0.0"}}'; }
refuses "a manifest kind the document does not list" "package.json" new_kind

new_exec() {
  edit docs/frozen-inputs.md 're.sub(r"^\| `executable file` \|.*\n", "", s, flags=re.M)'
}
refuses "an executable file the document does not list" "executable" new_exec

new_gemfile() { plant "$fixture/Gemfile" "gem 'rails'"; }
refuses "a Gemfile in a fixture" "Gemfile" new_gemfile

cargo_workspace() { plant Cargo.toml '[workspace]
members = ["crates/*", "evals/*/fixtures/*"]'; }
refuses "a Cargo workspace that globs the fixtures" "Cargo.toml" cargo_workspace

cargo_everything() { plant Cargo.toml '[workspace]
members = ["**"]'; }
refuses "a Cargo workspace that globs everything" "Cargo.toml" cargo_everything

npm_workspace() { plant package.json '{"workspaces": ["dashboard", "evals/**"]}'; }
refuses "an npm workspace that globs the fixtures" "package.json" npm_workspace

pnpm_workspace() { plant pnpm-workspace.yaml 'packages:
  - "evals/*/fixtures/*"'; }
refuses "a pnpm workspace that globs the fixtures" "pnpm-workspace.yaml" pnpm_workspace

go_work() { plant go.work 'go 1.22
use ./evals/x/fixtures/y'; }
refuses "a go.work that uses a fixture" "go.work" go_work

mix_umbrella() { plant mix.exs 'defmodule X do
  def project, do: [apps_path: "evals/x/fixtures"]
end'; }
refuses "a mix umbrella over the fixtures" "mix.exs" mix_umbrella

other_workspace() { plant Cargo.toml '[workspace]
members = ["crates/*"]'; }
accepts "a Cargo workspace that does not reach the fixtures" other_workspace

if [ "$failures" -ne 0 ]; then
  echo "$failures failed"
  exit 1
fi
echo "the check accepts and refuses what it should"
