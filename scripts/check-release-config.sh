#!/usr/bin/env bash
# Whether a built release evaluates its runtime config. A release reads config/runtime.exs at boot
# through a config provider, before the application is started, so config that calls the
# application's own code can crash the release at start; a unit test run under Mix cannot see
# that. This evaluates the release's config with HEPH_SLO_NOTICE_REPOSITORY set to a repository
# the shared cases accept, to one they refuse, and unset, and asks what the release made of it.
#
# usage: check-release-config.sh <command that runs the release> [args...]
#   for example: check-release-config.sh _build/prod/rel/control_plane/bin/control_plane
#   or, on the built image: check-release-config.sh docker run --rm --env DATABASE_URL \
#     --env HEPH_SLO_NOTICE_REPOSITORY --env RELEASE_DISTRIBUTION control-plane:ci /app/bin/control_plane
# The command is given the release's `eval` subcommand. DATABASE_URL is set here to a placeholder
# when it is not set, since the config refuses to start without one and nothing connects.
set -euo pipefail

if [ "$#" -lt 1 ]; then
  echo "usage: check-release-config.sh <command that runs the release> [args...]" >&2
  exit 2
fi

cd "$(git rev-parse --show-toplevel)"
cases=cases/repository

# The first line of a cases file that is not a comment: the strings are kept in those files alone.
first_case() { grep -v -e '^#' -e '^$' "$cases/$1" | head -n 1; }
accepted=$(first_case accepted.txt)
rejected=$(first_case rejected.txt)

export DATABASE_URL="${DATABASE_URL:-ecto://placeholder:placeholder@localhost:1/placeholder}"
export RELEASE_DISTRIBUTION="${RELEASE_DISTRIBUTION:-none}"

# Evaluates the release's config with the repository given (unset when empty); leaves what the
# release printed in $out and its exit status in $code.
release_eval() { # value -> sets code and out
  local value="$1"
  shift
  set +e
  if [ -n "$value" ]; then
    out=$(HEPH_SLO_NOTICE_REPOSITORY="$value" "$@" eval 'IO.inspect(Application.get_env(:control_plane, :slo))' 2>&1)
  else
    out=$(env -u HEPH_SLO_NOTICE_REPOSITORY "$@" eval 'IO.inspect(Application.get_env(:control_plane, :slo))' 2>&1)
  fi
  code=$?
  set -e
}

fail() {
  echo "release config: $1" >&2
  echo "$out" | head -n 20 >&2
  exit 1
}

release_eval "$accepted" "$@"
[ "$code" = 0 ] || fail "the release did not evaluate its config with HEPH_SLO_NOTICE_REPOSITORY=$accepted (exit $code)"
case "$out" in
  *"notice_repository: \"$accepted\""*) ;;
  *) fail "the release did not keep HEPH_SLO_NOTICE_REPOSITORY=$accepted" ;;
esac

release_eval "$rejected" "$@"
[ "$code" != 0 ] || fail "the release accepted HEPH_SLO_NOTICE_REPOSITORY=$rejected, which is not owner/name"
case "$out" in
  *"HEPH_SLO_NOTICE_REPOSITORY must be one repository"*) ;;
  *) fail "the release refused HEPH_SLO_NOTICE_REPOSITORY=$rejected but the error does not name the setting" ;;
esac

release_eval "" "$@"
[ "$code" = 0 ] || fail "the release did not evaluate its config with HEPH_SLO_NOTICE_REPOSITORY unset (exit $code)"

echo "the release evaluates its config with the repository setting valid, invalid and unset"
