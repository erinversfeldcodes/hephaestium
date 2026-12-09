# shellcheck shell=bash
# shellcheck disable=SC2034  # the names are read by the scripts that source this
# Shared by build-worker-image.sh and test-worker-image.sh: which executor version an image is for,
# and what the images are called. Source it; it runs nothing.

wi_fail() {
  echo "worker-image: $*" >&2
  exit 1
}

# The version the images are for: --version, else the version `executor --version` prints, from the
# executor named by --executor, HEPH_EXECUTOR, or the `executor` on PATH. No default: an image of
# another version is refused by every executor, so a guess is worse than a stop.
#   wi_version <explicit-version-or-empty> <executor-path-or-empty>
wi_version() {
  local explicit=${1:-} executor=${2:-${HEPH_EXECUTOR:-}} reported
  if [[ -n $explicit ]]; then
    printf '%s\n' "${explicit#v}"
    return
  fi
  if [[ -z $executor ]]; then
    executor=$(command -v executor || true)
  fi
  [[ -n $executor ]] || wi_fail "cannot tell which version to build for: pass --version X.Y.Z, or --executor PATH (or set HEPH_EXECUTOR), or put \`executor\` on PATH. The image's heph-hook must be the same version as the executor that runs it."
  [[ -x $executor ]] || wi_fail "the executor '$executor' is not an executable file"
  reported=$("$executor" --version 2>&1) || wi_fail "'$executor --version' failed: $reported"
  # "executor 0.99.1"
  [[ $reported =~ ^executor[[:space:]]+([^[:space:]]+)$ ]] || wi_fail "'$executor --version' printed '$reported', not 'executor VERSION'"
  printf '%s\n' "${BASH_REMATCH[1]}"
}

# A Docker tag cannot hold `+`.
wi_tag() {
  printf '%s\n' "${1//+/-}"
}

WI_BASE_NAME=${HEPH_WORKER_IMAGE_NAME:-heph-worker}
WI_GAZEBOLANG_NAME=${HEPH_WORKER_GAZEBOLANG_IMAGE_NAME:-heph-worker-gazebolang}
