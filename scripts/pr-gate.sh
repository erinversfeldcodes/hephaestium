#!/usr/bin/env bash
# Whether a pull request needs the paid evaluation gate before it may merge.
#
#   pr-gate.sh decide
#
# Read from the environment: EVENT_NAME, DRAFT (true or false), TITLE (the pull request's title),
# BASE and HEAD (commits), NO_SECRETS (true for a fork's or Dependabot's pull request, which gets
# no credential). It writes `run=true|false`, `reason=` and `digest=` to $GITHUB_OUTPUT (standard
# output when that is not set), and says why on standard error.
#
# The gate is needed only when the pull request would release (its title, which is the message a
# squash merge makes, or one of its commits, which a rebase merge keeps, is a feat, a fix, a perf
# or a breaking change) and it changes what a release ships (the digest of the head differs from
# the base's). A draft is gated when it is marked ready. Where a stored passing report for the
# head's digest exists nothing is run. A pull request that needs the gate and cannot have the
# credential fails here with the reason, so a contributor knows what to do.
set -euo pipefail

if [[ ${1:-} != decide ]]; then
  echo "usage: pr-gate.sh decide" >&2
  exit 2
fi

release=$(cd "$(dirname "$0")" && pwd)/release.sh
out=${GITHUB_OUTPUT:-/dev/stdout}

finish() { # run reason [digest]
  {
    echo "run=$1"
    echo "reason=$2"
    echo "digest=${3:-}"
  } >>"$out"
  echo "gate: $2" >&2
}

if [[ ${EVENT_NAME:?} != pull_request ]]; then
  finish false "this is not a pull request, so there is nothing to gate before a merge"
  exit 0
fi
if [[ ${DRAFT:-false} == true ]]; then
  finish false "a draft pull request is not gated: it is when it is marked ready for review"
  exit 0
fi

base=${BASE:?} head=${HEAD:?}
messages=()
while IFS= read -r -d '' message; do
  messages+=("$message")
done < <(git log -z --no-merges --format=%B "$base..$head")

if ! "$release" would-release "${TITLE:-}" "${messages[@]+"${messages[@]}"}"; then
  finish false "nothing in this pull request would release (its title is read as the squash commit's message and each commit as a rebase merge's), so there is nothing to evaluate"
  exit 0
fi

digest=$("$release" shipped-digest "$head")
if [[ $digest == "$("$release" shipped-digest "$base")" ]]; then
  finish false "this pull request changes no shipped content (only evals, docs and top-level documents), so a release would not change"
  exit 0
fi

if "$release" stored-report "$digest" >/dev/null 2>&1; then
  finish false "a stored passing gate report exists for shipped content $digest: nothing is run and nothing is spent" "$digest"
  exit 0
fi

if [[ ${NO_SECRETS:-false} == true ]]; then
  echo "gate: this pull request would release and changes shipped content, so it needs the evaluation gate, and the gate needs a credential that a pull request from a fork or from Dependabot is not given. Push the change to a branch of this repository (a person with write access), or change the title to a type that does not release if the change is not meant to." >&2
  exit 1
fi

finish true "this pull request would release and changes shipped content $digest, and no passing report is stored for it: the gate runs" "$digest"
