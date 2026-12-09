#!/usr/bin/env bash
# Build the worker images: the base (worker-image/Dockerfile) and the one for gazebolang
# (worker-image/gazebolang.Dockerfile), each tagged with the version of the executor that will
# run them, because the executor refuses an image whose `heph-hook --version` is another version.
#
#   scripts/build-worker-image.sh [--executor PATH | --version X.Y.Z] [--hook-from source|release]
#                                 [--platform linux/arm64|linux/amd64] [--base-only]
#
# The version is, in order: --version; the version `executor --version` prints, for --executor,
# $HEPH_EXECUTOR or the `executor` on PATH. There is no default. It is given to the build as
# HEPHAESTIUM_VERSION (compiled into the command check built from source, and the name of the
# release the command check is taken from) and is the image tag:
#
#   heph-worker:<version>              the base: git, Node, Claude Code, heph-hook
#   heph-worker-gazebolang:<version>   FROM the base, with gazebolang's toolchain
#
# --hook-from source (the default) builds heph-hook from this checkout, so it works before a
# release holds the version; use it with an executor built from this same checkout.
# --hook-from release takes heph-hook from the v<version> release's tarball for the image's
# architecture, checked against the release's SHA256SUMS; use it with a released executor.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=lib/worker-image.sh
. "$here/lib/worker-image.sh"
cd "$here/.."

executor=
version=
hook_from=source
platform=
base_only=false
while [[ $# -gt 0 ]]; do
  case $1 in
    --executor) executor=${2:?--executor needs a path}; shift 2 ;;
    --version) version=${2:?--version needs a version}; shift 2 ;;
    --hook-from) hook_from=${2:?--hook-from needs source or release}; shift 2 ;;
    --platform) platform=${2:?--platform needs linux/arm64 or linux/amd64}; shift 2 ;;
    --base-only) base_only=true; shift ;;
    -h | --help) sed -n '2,19p' "$0"; exit 0 ;;
    *) wi_fail "unknown argument '$1' (see --help)" ;;
  esac
done
case $hook_from in source | release) ;; *) wi_fail "--hook-from is source or release, not '$hook_from'" ;; esac
command -v docker >/dev/null || wi_fail "docker is not installed or not on PATH"
docker info >/dev/null 2>&1 || wi_fail "the Docker daemon is not running or not reachable"

version=$(wi_version "$version" "$executor")
tag=$(wi_tag "$version")
base="$WI_BASE_NAME:$tag"
gazebolang="$WI_GAZEBOLANG_NAME:$tag"
platform_args=()
[[ -z $platform ]] || platform_args=(--platform "$platform")

echo "worker-image: building for executor version $version (hook from $hook_from)" >&2
docker build "${platform_args[@]+"${platform_args[@]}"}" \
  --file worker-image/Dockerfile \
  --build-arg "HEPHAESTIUM_VERSION=$version" \
  --build-arg "HEPH_HOOK_FROM=$hook_from" \
  --tag "$base" .

# Prove it before the second image is built on it: the executor will ask exactly this.
reported=$(docker run --rm "$base" /usr/local/bin/heph-hook --version)
[[ $reported == "heph-hook $version" ]] \
  || wi_fail "$base reports '$reported', and the executor is version $version; the image would be refused"

if ! $base_only; then
  docker build "${platform_args[@]+"${platform_args[@]}"}" \
    --file worker-image/gazebolang.Dockerfile \
    --build-arg "BASE=$base" \
    --tag "$gazebolang" worker-image
fi

echo
echo "built:"
docker image ls --format '{{.Repository}}:{{.Tag}}  {{.Size}}' | { grep -E "^($WI_BASE_NAME|$WI_GAZEBOLANG_NAME):${tag}[[:space:]]" || true; } | sed 's/^/  /'
echo
if $base_only; then image=$base; else image=$gazebolang; fi
echo "run a worker with:"
echo "  heph worker --control-plane https://<host> --container $image --workloads 3"
