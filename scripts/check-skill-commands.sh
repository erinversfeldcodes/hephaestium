#!/usr/bin/env bash
# Whether the worker image holds every command the skills tell a run to use. The skills of the
# pinned Athenaeum release name commands in backticks (`heph load -- <command>`, `git diff`); a
# contained run that follows one needs the command in its image, and nothing else finds out that it
# is not there until a run tries it.
#
# This reads text and builds nothing: the list of commands (worker-image/skill-commands.txt) is
# checked against what the Dockerfiles install in their final stages (a `COPY` into a bin
# directory, an `ln -s` into /usr/local/bin, an `apt-get install`, the Rust image's cargo bin
# directory, and the one npm package that gives `claude`). It proves the Dockerfiles say the command
# is installed, not that a built image runs it; the image's own checks (scripts/test-worker-image.sh)
# run it.
#
# usage: check-skill-commands.sh [--list FILE] [--dockerfile FILE]... [--skills DIR | --pinned]
#   --skills DIR  also read DIR/*/SKILL.md and fail when a skill names a command the list lacks, or
#                 the list names one no skill does
#   --pinned      the same, with the skills of the Athenaeum release this repository's lock names
#                 (the checkout cargo made of the commit Cargo.lock pins, so the workspace must
#                 have been built or fetched first)
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
list=worker-image/skill-commands.txt
dockerfiles=()
skills=
while (($#)); do
  case $1 in
    --list) list=${2:?--list needs a file}; shift 2 ;;
    --dockerfile) dockerfiles+=("${2:?--dockerfile needs a file}"); shift 2 ;;
    --skills) skills=${2:?--skills needs a directory}; shift 2 ;;
    --pinned)
      # The commit Cargo.lock pins, and the checkout cargo made of it: nothing is downloaded and
      # `cargo metadata` is not asked, since it would need the crates of every platform.
      commit=$(awk '/^name = "athenaeum"$/ {found = 1} found && /^source = / {print; exit}' Cargo.lock | sed -n 's/.*#\([0-9a-f]\{7,40\}\)".*/\1/p')
      [[ -n $commit ]] || { echo "check-skill-commands: Cargo.lock does not pin athenaeum from a git commit" >&2; exit 2; }
      checkout=
      for candidate in "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/athenaeum-*/"${commit:0:7}"*; do
        [[ -d $candidate/skills ]] && { checkout=$candidate; break; }
      done
      [[ -n $checkout ]] || { echo "check-skill-commands: the Athenaeum checkout ${commit:0:7} is not in cargo's git cache; build the workspace first" >&2; exit 2; }
      skills=$checkout/skills
      shift ;;
    *) echo "check-skill-commands: unknown argument $1" >&2; exit 2 ;;
  esac
done
((${#dockerfiles[@]})) || dockerfiles=(worker-image/Dockerfile worker-image/gazebolang.Dockerfile)

failures=0
fail() { echo "FAIL: $1" >&2; failures=$((failures + 1)); }

# What the final stage of each Dockerfile does, as one logical line each: continuation lines
# joined, comments and blank lines gone. The stages before the last are builders and install
# nothing into the image.
final_stage() {
  awk '
    /^FROM / { text = ""; next }
    { text = text $0 "\n" }
    END { printf "%s", text }
  ' "$1" | sed -e ':a' -e '/\\$/{N;s/\\\n[[:space:]]*/ /;ba' -e '}' | grep -Ev '^[[:space:]]*(#|$)' || true
}

steps=$(for file in "${dockerfiles[@]}"; do final_stage "$file"; done)

# The programs the official Rust image's cargo bin directory holds (rustup's proxies).
rust_programs=" cargo rustc rustup rustfmt cargo-fmt cargo-clippy clippy-driver rustdoc rust-gdb rust-lldb "

installed() {
  local command=$1 line word
  while IFS= read -r line; do
    case $line in
      COPY\ * | ADD\ *)
        # The destination is the last word. Into a bin directory it names the file, or the
        # directory, and then the files are the sources' names.
        local words=() destination
        read -ra words <<<"$line"
        destination=${words[${#words[@]} - 1]}
        case $destination in
          /usr/local/bin/"$command" | /usr/local/cargo/bin/"$command") return 0 ;;
          /usr/local/bin | /usr/local/bin/ | /usr/local/cargo/bin | /usr/local/cargo/bin/)
            for word in "${words[@]:1:${#words[@]}-2}"; do
              [[ $word == -* ]] && continue
              [[ ${word##*/} == "$command" ]] && return 0
              if [[ $word == /usr/local/cargo/bin && $rust_programs == *" $command "* ]]; then return 0; fi
            done ;;
        esac ;;
      RUN\ *)
        # ln -s TARGET /usr/local/bin/NAME
        if [[ $line =~ ln[[:space:]]+-s[[:space:]]+[^[:space:]]+[[:space:]]+/usr/local/bin/$command([[:space:]]|$) ]]; then return 0; fi
        # apt-get install ... NAME ... (up to the next command)
        if [[ $line =~ apt-get[[:space:]]+install[[:space:]]([^\&\;]*) ]]; then
          for word in ${BASH_REMATCH[1]}; do
            [[ $word == "$command" ]] && return 0
          done
        fi
        # npm install -g PACKAGE: `claude` is the one binary a package gives that is used.
        if [[ $command == claude && $line == *"npm install -g "*"@anthropic-ai/claude-code"* ]]; then return 0; fi ;;
    esac
  done <<<"$steps"
  return 1
}

# The commands the list names, with the skill each is named by.
commands=()
while read -r command skill _; do
  [[ -z $command || $command == \#* ]] && continue
  [[ -n ${skill:-} ]] || { fail "$list: '$command' has no skill beside it"; continue; }
  commands+=("$command")
  installed "$command" || fail "the skill '$skill' names '$command', and the worker image does not install it"
done <"$list"

if [[ -n $skills ]]; then
  [[ -d $skills ]] || { echo "check-skill-commands: no skills at $skills" >&2; exit 2; }
  named=()
  # shellcheck disable=SC2016 # the backticks are the text being looked for
  for file in "$skills"/*/SKILL.md; do
    while read -r command; do
      [[ -z $command ]] && continue
      named+=("$command")
      grep -Eq "^${command}[[:space:]]+$(basename "$(dirname "$file")")([[:space:]]|\$)" "$list" \
        || fail "$(basename "$(dirname "$file")") names '$command' and $list does not list it for that skill"
    done < <(grep -oE '`[a-z][a-z0-9-]* [^`]*`' "$file" | sed -E 's/^`([a-z][a-z0-9-]*) .*/\1/' | sort -u)
  done
  while read -r command skill _; do
    [[ -z $command || $command == \#* ]] && continue
    if ! { [[ -f $skills/$skill/SKILL.md ]] && grep -Eq "\`${command} [^\`]*\`" "$skills/$skill/SKILL.md"; }; then
      fail "$list says '$skill' names '$command', and the skill at $skills does not"
    fi
  done <"$list"
fi

if ((failures)); then
  echo "check-skill-commands: $failures problem(s)" >&2
  exit 1
fi
echo "check-skill-commands: ${#commands[@]} command(s) the skills name, each installed by the worker image${skills:+, and the list matches the skills in $skills}"
