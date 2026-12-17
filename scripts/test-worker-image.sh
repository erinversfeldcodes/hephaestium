#!/usr/bin/env bash
# Prove a worker image does what a contained run needs of it, with no model call and no credential.
#
#   scripts/test-worker-image.sh [--executor PATH | --version X.Y.Z] [--gazebolang DIR]
#                                [--gates format,lint] [--skip-build] [--hook-from source|release]
#                                [--network NAME] [--proxy URL] [--env NAME=VALUE]...
#
# It builds both images (scripts/build-worker-image.sh) unless --skip-build, then runs each check
# in a container started with the SAME limits as the executor's container module
# (crates/heph/src/container.rs): --user HOSTUID:HOSTGID, --cap-drop ALL, --security-opt
# no-new-privileges, the --tmpfs of /tmp (read from the container module, so that this test follows
# it: executable and of a stated size), one read-write bind mount of the run directory at the same
# path, TMPDIR=/tmp whatever the host has, and a HOME inside the mount (the executor gives a run
# HOME=<run directory>/.tool-home, and a command that names none the same). Then:
#
#   1. the base image: heph-hook --version equals the executor's version, is root-owned and not
#      writable, claude --version is the pinned version, gh is the pinned version, HOME is writable and not /,
#      TMPDIR is /tmp, and a program written to TMPDIR runs;
#   2. the gazebolang image: just, cargo nextest, cargo deny, cargo audit, rustc (the version of
#      the repository's rust-toolchain.toml), node and git run, and cargo builds a small project
#      with a build script (which runs a program from TMPDIR) as the user with no passwd entry;
#   3. nothing of the host's: no credential variable in the container's environment, no git
#      credential configuration, and the host's home is not there;
#   4. with a clone of gazebolang (--gazebolang DIR, made on the host by `gh repo clone`; if not
#      given, a shallow one is made for this test and removed) bind-mounted as the run's workspace,
#      the manifest's gates named by --gates (default: format,lint) run as the manifest says. A gate
#      whose `requires` names a variable this test does not have (a database, a secret) is
#      reported as not run and why; it is never faked.
#
# The network is Docker's default (open), as `heph worker --container-open-network` is, because
# cargo must reach crates.io. To test with the limited network of docs/isolation.md, start it with
# scripts/container-network.sh up and pass --network heph-run --proxy http://heph-proxy:3128 (or
# HEPH_CONTAINER_NETWORK and HEPH_CONTAINER_PROXY), the same words `heph worker` takes.
#
# --env passes one variable to every check, for a gate that needs fewer parallel jobs on a small
# Docker VM (--env CARGO_BUILD_JOBS=1 --env CMAKE_BUILD_PARALLEL_LEVEL=1).
#
# The container is never given the host's credentials: the clone is made on the host, and no
# variable is passed in but the ones named below.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=lib/worker-image.sh
. "$here/lib/worker-image.sh"
cd "$here/.."

executor=
version=
clone=
gates=format,lint
extra_env=()
skip_build=false
hook_from=source
network=${HEPH_CONTAINER_NETWORK:-}
proxy=${HEPH_CONTAINER_PROXY:-}
while [[ $# -gt 0 ]]; do
  case $1 in
    --executor) executor=${2:?--executor needs a path}; shift 2 ;;
    --version) version=${2:?--version needs a version}; shift 2 ;;
    --gazebolang) clone=${2:?--gazebolang needs a directory}; shift 2 ;;
    --gates) gates=${2:?--gates needs a comma-separated list}; shift 2 ;;
    --env) extra_env+=(-e "${2:?--env needs NAME=VALUE}"); shift 2 ;;
    --skip-build) skip_build=true; shift ;;
    --hook-from) hook_from=${2:?--hook-from needs source or release}; shift 2 ;;
    --network) network=${2:?--network needs a name}; shift 2 ;;
    --proxy) proxy=${2:?--proxy needs a url}; shift 2 ;;
    -h | --help) sed -n '2,38p' "$0"; exit 0 ;;
    *) wi_fail "unknown argument '$1' (see --help)" ;;
  esac
done
command -v docker >/dev/null || wi_fail "docker is not installed or not on PATH"
docker info >/dev/null 2>&1 || wi_fail "the Docker daemon is not running or not reachable"

version=$(wi_version "$version" "$executor")
tag=$(wi_tag "$version")
base="$WI_BASE_NAME:$tag"
gazebolang="$WI_GAZEBOLANG_NAME:$tag"

failures=0
pass() { printf '  ok    %s\n' "$*"; }
bad() {
  printf '  FAIL  %s\n' "$*" >&2
  failures=$((failures + 1))
}

if ! $skip_build; then
  "$here/build-worker-image.sh" --version "$version" --hook-from "$hook_from"
fi
for image in "$base" "$gazebolang"; do
  docker image inspect "$image" >/dev/null 2>&1 \
    || wi_fail "the image $image does not exist: run scripts/build-worker-image.sh --version $version, or leave out --skip-build"
done

# The run directory, laid out as the executor lays one out: the workspace in it, and the tools' home
# beside the workspace. It is the only thing mounted.
# Under the home directory by default, because a Docker daemon in a VM (Colima, Docker Desktop)
# sees the home directory and not always the system's temporary directory, and a bind mount of a
# directory it cannot see fails. HEPH_TEST_SCRATCH names another parent.
scratch_parent=${HEPH_TEST_SCRATCH:-${XDG_CACHE_HOME:-$HOME/.cache}/heph-worker-image}
mkdir -p "$scratch_parent"
scratch=$(mktemp -d "$scratch_parent/test.XXXXXX")
scratch=$(cd "$scratch" && pwd -P)
made_clone=false
container_name="heph-test-worker-image-$$"
cleanup() {
  docker rm -f "$container_name" >/dev/null 2>&1 || true
  rm -rf "$scratch"
}
trap cleanup EXIT
run_dir=$scratch/run
mkdir -p "$run_dir/.tool-home"
# The daemon must be able to see the run directory, or every check below fails with the daemon's
# own words about the mount; say it once, here.
docker run --rm --mount "type=bind,src=$run_dir,dst=$run_dir" "$base" test -d "$run_dir/.tool-home" >/dev/null 2>&1 \
  || wi_fail "the Docker daemon cannot bind-mount $run_dir (a daemon in a VM sees only some directories): set HEPH_TEST_SCRATCH to a directory under your home directory"

# The tmpfs the executor mounts on /tmp, as the container module states it.
# `-E` so that it reads on both GNU and BSD sed; the constant may be `pub` or `pub(crate)`.
tmpfs=$(sed -En 's/^(pub(\([a-z]+\))? )?const TMPFS: &str = "(.*)";$/\3/p' crates/heph/src/container.rs)
[[ -n $tmpfs ]] || wi_fail "crates/heph/src/container.rs has no '[pub] const TMPFS: &str = \"...\";' to read the /tmp mount from"

# What the executor's container module puts on every command (limits(), wrap(), network_flags()).
contained() {
  local image=$1
  shift
  local words=(
    docker run --rm --init --name "$container_name"
    --user "$(id -u):$(id -g)" --cap-drop ALL --security-opt no-new-privileges --tmpfs "$tmpfs"
    --mount "type=bind,src=$run_dir,dst=$run_dir" --workdir "$run_dir"
    -e HOME="$run_dir/.tool-home" -e TMPDIR=/tmp
  )
  words+=("${extra_env[@]+"${extra_env[@]}"}")
  if [[ -n $network ]]; then
    words+=(--network "$network")
  fi
  if [[ -n $proxy ]]; then
    for variable in HTTP_PROXY HTTPS_PROXY http_proxy https_proxy; do
      words+=(-e "$variable=$proxy")
    done
    words+=(-e "NO_PROXY=localhost,127.0.0.1")
  fi
  "${words[@]}" "$image" "$@"
}

expect() { # expect <label> <image> <expected-prefix> <command...>
  local label=$1 image=$2 prefix=$3 output
  shift 3
  if ! output=$(contained "$image" "$@" 2>&1); then
    bad "$label: '$*' failed: $output"
  elif [[ $output == "$prefix"* ]]; then
    pass "$label: $(head -n1 <<<"$output")"
  else
    bad "$label: '$*' printed '$output', expected it to start with '$prefix'"
  fi
}

echo "worker image test: executor version $version; flags as crates/heph/src/container.rs; network: ${network:-open (docker default)}"

echo "base image $base"
expect "heph-hook is the executor's version" "$base" "heph-hook $version" /usr/local/bin/heph-hook --version
# The load helper is `heph` in the image and does nothing but `load`: a contained run gains no
# `heph worker`, `heph run` or anything that reaches the control plane or the code host.
expect "heph is the load helper of the executor's version" "$base" "heph-load $version" /usr/local/bin/heph --version
for refused in "worker" "run 1" "attach x" "sync"; do
  # shellcheck disable=SC2086 # the words are the point
  if contained "$base" /usr/local/bin/heph $refused >/dev/null 2>&1; then
    bad "heph $refused ran in the image"
  else
    pass "heph $refused is refused in the image"
  fi
done
expect "heph load runs a command and gives its answer" "$base" "ran" sh -c 'HEPH_LOAD_LEDGER=/dev/null /usr/local/bin/heph load -- echo ran'
# Every command a skill names is on the image's PATH (worker-image/skill-commands.txt).
for image in "$base" "$gazebolang"; do
  while read -r command _; do
    [[ -z $command || $command == \#* ]] && continue
    if contained "$image" sh -c "command -v $command" >/dev/null 2>&1; then
      pass "$command, which a skill names, is in $image"
    else
      bad "$command, which a skill names, is not in $image"
    fi
  done <worker-image/skill-commands.txt
done
gh_pin=$(sed -n 's/^ARG GH_VERSION=//p' worker-image/Dockerfile)
claude_pin=$(sed -n 's/^ARG CLAUDE_CODE_VERSION=//p' worker-image/Dockerfile)
expect "claude is the pinned version" "$base" "$claude_pin " claude --version
expect "git runs" "$base" "git version" git --version
expect "node runs" "$base" "v" node --version
mode=$(contained "$base" stat -c '%U:%G %a' /usr/local/bin/heph-hook 2>&1) || mode="could not stat: $mode"
if [[ $mode == "root:root 555" ]]; then pass "heph-hook is root-owned and read-only ($mode)"; else bad "heph-hook is '$mode', not 'root:root 555'"; fi
if contained "$base" sh -c 'echo x >> /usr/local/bin/heph-hook' >/dev/null 2>&1; then
  bad "the run's user can write to /usr/local/bin/heph-hook"
else
  pass "the run's user cannot write to /usr/local/bin/heph-hook"
fi
# shellcheck disable=SC2016 # the shell in the container expands them
if contained "$base" sh -c 'echo ok > "$HOME/probe" && echo ok > /tmp/probe && echo ok > "$PWD/probe"' >/dev/null 2>&1; then
  pass "the run's user can write its HOME, /tmp and the run directory"
else
  bad "the run's user cannot write its HOME, /tmp or the run directory"
fi

expect "gh is the pinned version" "$base" "gh version $gh_pin " gh --version
# The registry creates a package from a workflow's token only when the image says which repository
# it comes from; the derived image takes the label from the base.
for image in "$base" "$gazebolang"; do
  source_label=$(docker image inspect --format '{{ index .Config.Labels "org.opencontainers.image.source" }}' "$image")
  if [[ $source_label == "https://github.com/erinversfeldcodes/hephaestium" ]]; then
    pass "$image names its source repository"
  else
    bad "$image has no org.opencontainers.image.source label ('$source_label'): the registry refuses a first push without it"
  fi
done

# The executor refuses a repository's image whose base label is missing or of another release
# line, so the base must carry it, with the release it was built from, and the derived image
# inherits it.
for image in "$base" "$gazebolang"; do
  base_label=$(docker image inspect --format '{{ index .Config.Labels "dev.hephaestium.worker-base" }}' "$image")
  if [[ -n $base_label && $base_label == "$(docker image inspect --format '{{ index .Config.Labels "org.opencontainers.image.version" }}' "$base")" ]]; then
    pass "$image carries the base label ($base_label)"
  else
    bad "$image has no dev.hephaestium.worker-base label equal to the release it was built from ('$base_label')"
  fi
done

# shellcheck disable=SC2016 # the shell in the container expands them
if contained "$base" sh -c 'test "$HOME" != / && test -w "$HOME" && touch "$HOME/probe"' >/dev/null 2>&1; then
  pass "HOME is writable and is not /"
else
  bad "HOME is / or is not writable by the run's user"
fi
# shellcheck disable=SC2016 # the shell in the container expands them
expect "TMPDIR is the container's /tmp" "$base" "/tmp" sh -c 'printf %s "$TMPDIR"'
# shellcheck disable=SC2016 # the shell in the container expands them
expect "a program written to TMPDIR runs" "$base" "ran" sh -c 'printf "#!/bin/sh\necho ran\n" > "$TMPDIR/probe.sh" && chmod +x "$TMPDIR/probe.sh" && "$TMPDIR/probe.sh"'

echo "nothing of the host's"
environment=$(contained "$base" env 2>&1) || bad "env failed: $environment"
if grep -Eiq '^[A-Za-z_]*(TOKEN|SECRET|PASSWORD|API_KEY|CREDENTIAL)[A-Za-z_]*=' <<<"$environment"; then
  bad "the container's environment holds a credential-like variable: $(grep -Eio '^[A-Za-z_]*(TOKEN|SECRET|PASSWORD|API_KEY|CREDENTIAL)[A-Za-z_]*' <<<"$environment" | tr '\n' ' ')"
else
  pass "no credential-like variable in the container's environment"
fi
if [[ -n $(contained "$base" sh -c 'git config --global --list 2>/dev/null; git config --system --list 2>/dev/null' 2>&1) ]]; then
  bad "the image has a git configuration (a credential helper could be in it)"
else
  pass "no git configuration in the image"
fi

echo "gazebolang image $gazebolang"
expect "just runs" "$gazebolang" "just " just --version
expect "cargo-nextest runs" "$gazebolang" "cargo-nextest " cargo nextest --version
expect "cargo-deny runs" "$gazebolang" "cargo-deny " cargo deny --version
expect "cargo-audit runs" "$gazebolang" "cargo-audit" cargo audit --version
expect "clippy runs" "$gazebolang" "clippy " cargo clippy --version
expect "rustfmt runs" "$gazebolang" "rustfmt " cargo fmt --version
expect "node runs" "$gazebolang" "v" node --version
expect "heph-hook is still the executor's version" "$gazebolang" "heph-hook $version" /usr/local/bin/heph-hook --version

# A build script that runs a program from TMPDIR, built by the user the container runs as, who has
# no passwd entry and so no home but the one given: what cargo, cc and cmake do on a real run.
tiny=$run_dir/tiny
mkdir -p "$tiny/src"
cat >"$tiny/Cargo.toml" <<'TOML'
[package]
name = "tiny"
version = "0.0.0"
edition = "2021"
build = "build.rs"
TOML
echo 'fn main() { println!("built"); }' >"$tiny/src/main.rs"
cat >"$tiny/build.rs" <<'RUST'
use std::os::unix::fs::PermissionsExt;
fn main() {
    let dir = std::env::var("TMPDIR").expect("TMPDIR");
    let probe = std::path::Path::new(&dir).join("probe-from-build-script.sh");
    std::fs::write(&probe, "#!/bin/sh\necho ran\n").expect("write to TMPDIR");
    std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let out = std::process::Command::new(&probe).output().expect("a program in TMPDIR runs");
    assert!(out.status.success());
}
RUST
if output=$(contained "$gazebolang" sh -c "cd $tiny && cargo build --offline --quiet" 2>&1); then
  pass "cargo builds a project with a build script that runs a program from TMPDIR"
else
  bad "cargo build of a small project with a build script failed: $output"
fi

echo "gazebolang's gates"
if [[ -z $clone ]]; then
  command -v gh >/dev/null || wi_fail "gh is needed to clone gazebolang on the host; or pass --gazebolang DIR with a clone"
  clone=$scratch/clone
  made_clone=true
  gh repo clone erinversfeldcodes/gazebolang "$clone" -- --depth 1 --quiet
fi
[[ -f $clone/.athenaeum/manifest.toml ]] || wi_fail "$clone has no .athenaeum/manifest.toml: it is not a gazebolang clone"
# The clone is the workspace: copied (not mounted from where it is) so a gate cannot change the
# user's checkout, and so the mount is the run directory, as for a real run.
if $made_clone; then mv "$clone" "$run_dir/workspace"; else cp -R "$clone" "$run_dir/workspace"; fi
manifest=$run_dir/workspace/.athenaeum/manifest.toml

toolchain=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$run_dir/workspace/rust-toolchain.toml")
expect "rustc is the version of rust-toolchain.toml ($toolchain)" "$gazebolang" "rustc $toolchain " rustc --version

# One gate's command and the variables it requires, read from the manifest's tables.
gate_run() { # gate_run <name>
  awk -v table="[gates.$1]" '
    /^\[/ { in_table = ($0 == table); next }
    in_table && /^run *=/ { sub(/^run *= *\[/, ""); sub(/\] *$/, ""); gsub(/"/, ""); gsub(/, */, " "); print; exit }
  ' "$manifest"
}
gate_requires() { # gate_requires <name>: the variable names the gate requires
  awk -v table="[gates.$1.requires]" '
    /^\[/ { in_table = ($0 == table); next }
    in_table && /^[A-Za-z_][A-Za-z0-9_]* *=/ { split($0, parts, " *= *"); print parts[1] }
  ' "$manifest"
}

ran=()
IFS=',' read -r -a wanted <<<"$gates"
for gate in "${wanted[@]}"; do
  command=$(gate_run "$gate")
  if [[ -z $command ]]; then
    bad "gate '$gate' is not in the manifest"
    continue
  fi
  missing=()
  for name in $(gate_requires "$gate"); do
    [[ -n ${!name:-} ]] || missing+=("$name")
  done
  if [[ ${#missing[@]} -gt 0 ]]; then
    printf '  skip  %s (%s): not run, it requires %s, which this test does not have\n' "$gate" "$command" "${missing[*]}"
    continue
  fi
  start=$(date +%s)
  # shellcheck disable=SC2086 # the command is the manifest's words
  if output=$(contained "$gazebolang" sh -c "cd $run_dir/workspace && $command" 2>&1); then
    pass "gate $gate: $command ($(($(date +%s) - start)) s)"
    ran+=("$gate")
  else
    bad "gate $gate: $command failed after $(($(date +%s) - start)) s. The last of its output:"
    tail -n 40 <<<"$output" >&2
  fi
done

# The gates the manifest has that were not asked for, so what was not proven is said.
while read -r gate; do
  case ",$gates," in
    *",$gate,"*) ;;
    *)
      needs=$(gate_requires "$gate" | tr '\n' ' ')
      printf '  skip  %s: not asked for%s\n' "$gate" "${needs:+ (it requires $needs)}"
      ;;
  esac
done < <(sed -n 's/^\[gates\.\([A-Za-z0-9_-]*\)\]$/\1/p' "$manifest")

echo
if [[ $failures -gt 0 ]]; then
  echo "worker image test: $failures check(s) FAILED" >&2
  exit 1
fi
echo "worker image test: passed (gates run: ${ran[*]:-none})"
