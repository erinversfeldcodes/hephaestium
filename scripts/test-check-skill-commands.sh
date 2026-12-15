#!/usr/bin/env bash
# The check of the commands the skills name, against the real list and Dockerfiles and against
# copies of them with one fault planted in each. It shows the check passes what the repository has
# and refuses each fault; it does not build an image, so it shows what the Dockerfiles say and not
# what a built image holds.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
check="$PWD/scripts/check-skill-commands.sh"
base=$PWD/worker-image/Dockerfile
gazebolang=$PWD/worker-image/gazebolang.Dockerfile
list=$PWD/worker-image/skill-commands.txt
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

pass() { echo "ok   $1"; }
fail() { echo "FAIL $1" >&2; failures=$((failures + 1)); }

# holds <description> <args...>: the check passes.
holds() {
  local description=$1
  shift
  if "$check" "$@" >"$scratch/out" 2>&1; then pass "$description"; else fail "$description: $(cat "$scratch/out")"; fi
}
# refuses <description> <message> <args...>: the check fails, saying the message.
refuses() {
  local description=$1 message=$2
  shift 2
  if "$check" "$@" >"$scratch/out" 2>&1; then
    fail "$description: it passed"
  elif grep -qF -- "$message" "$scratch/out"; then
    pass "$description"
  else
    fail "$description: it failed without saying '$message': $(cat "$scratch/out")"
  fi
}

# A skills directory whose one skill names these commands in backticks.
skills() {
  local name=$1 skill=$2
  shift 2
  mkdir -p "$scratch/$name/$skill"
  # shellcheck disable=SC2016 # the backticks are the text being written
  printf 'Run `%s` to see.\n' "$@" >"$scratch/$name/$skill/SKILL.md"
  printf '%s\n' "$scratch/$name"
}

holds "the repository's list is installed by the repository's Dockerfiles"

# The image as it was published: no `heph` at all. This is the fault the check was written for.
grep -v '/usr/local/bin/heph$' "$base" >"$scratch/Dockerfile.noheph"
refuses "an image with no heph in it is refused" "names 'heph', and the worker image does not install it" \
  --dockerfile "$scratch/Dockerfile.noheph" --dockerfile "$gazebolang"

# A command that is a prefix of an installed one is not installed by it: heph-hook is not heph.
{ grep -v '/usr/local/bin/heph$' "$base"; } >"$scratch/Dockerfile.hookonly"
grep -q 'heph-hook' "$scratch/Dockerfile.hookonly" || fail "the Dockerfile no longer installs heph-hook"
refuses "heph-hook in the image does not stand for heph" "does not install it" \
  --dockerfile "$scratch/Dockerfile.hookonly" --dockerfile "$gazebolang"

# A command in a comment, or used by a RUN line after it was installed elsewhere, is not an install.
{ cat "$scratch/Dockerfile.noheph"; printf '# COPY --from=hook /heph-load /usr/local/bin/heph\nRUN heph --version\n'; } >"$scratch/Dockerfile.mention"
refuses "a comment and a use are not an install" "does not install it" \
  --dockerfile "$scratch/Dockerfile.mention" --dockerfile "$gazebolang"

# A planted entry naming a command nothing installs.
{ cat "$list"; echo "heph-missing-tool verify-and-followup"; } >"$scratch/list.planted"
refuses "a planted skill command that is not installed is refused" \
  "names 'heph-missing-tool', and the worker image does not install it" --list "$scratch/list.planted"

# A command installed only in a stage before the last is not in the image.
{ printf 'FROM alpine AS builder\nRUN apk add heph-missing-tool && ln -s a /usr/local/bin/heph-missing-tool\nFROM debian\nRUN true\n'; } >"$scratch/Dockerfile.builder"
echo "heph-missing-tool verify-and-followup" >"$scratch/list.tool"
refuses "a command installed only in a builder stage is refused" "names 'heph-missing-tool', and the worker image does not install it" \
  --list "$scratch/list.tool" --dockerfile "$scratch/Dockerfile.builder"

# What the installing steps are, one by one, with the commands of the real Dockerfiles.
printf 'git x\njust x\ncargo x\ncargo-nextest x\nnode x\nnpm x\nnpx x\nclaude x\ngh x\nheph-hook x\n' >"$scratch/list.installs"
holds "a COPY, an apt-get install, an ln -s, the Rust image's cargo directory and the npm package are each an install" \
  --list "$scratch/list.installs"
printf 'make x\n' >"$scratch/list.apt"
refuses "a command that no step installs is refused whatever its name" "does not install it" --list "$scratch/list.apt"

# The skills of a release against the list.
named=$(skills named-ok verify-and-followup 'heph load -- <command>')
named=$(skills named-ok mutation-probe 'git diff')
printf 'heph verify-and-followup\ngit mutation-probe\n' >"$scratch/list.two"
holds "a list that matches the skills holds" --list "$scratch/list.two" --skills "$named"

skills_new=$(skills named-new verify-and-followup 'heph load -- <command>' 'heph-unknown --flag')
refuses "a skill that names a command the list lacks is refused" \
  "names 'heph-unknown' and $scratch/list.two does not list it" --list "$scratch/list.two" --skills "$skills_new"

skills_gone=$(skills named-gone verify-and-followup 'verdict')
refuses "a list that names a command the skill no longer does is refused" \
  "says 'verify-and-followup' names 'heph', and the skill" --list "$scratch/list.two" --skills "$skills_gone"

# A word alone in backticks is a field or a value and not a command to run.
skills_words=$(skills named-words verify-and-followup 'verdict')
printf 'heph verify-and-followup\n' >"$scratch/list.one"
refuses "a single word in backticks is not read as a command" "says 'verify-and-followup' names 'heph'" \
  --list "$scratch/list.one" --skills "$skills_words"

# --pinned reads the checkout cargo made of the commit Cargo.lock pins, and asks cargo for nothing:
# with a cargo home that holds no such checkout it says so, and does not try to download.
CARGO_HOME=$scratch/empty-cargo-home refuses "--pinned with no checkout in cargo's cache says to build first, and downloads nothing" \
  "is not in cargo's git cache; build the workspace first" --pinned

if ((failures)); then
  echo "$failures check(s) failed" >&2
  exit 1
fi
echo "all passed"
