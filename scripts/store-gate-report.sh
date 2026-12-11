#!/usr/bin/env bash
# Store a passing gate report on the `gate-reports` branch, which holds `reports/<digest>.json` and
# `reports/<digest>.results.json` for the shipped content each measured, and nothing else.
#
#   store-gate-report.sh DIGEST REPORT RESULTS
#
# The branch is created, empty of anything else, the first time. A report that did not pass, or
# that measured other content than DIGEST, is refused. Storing what is already stored changes
# nothing. A push that loses a race is tried again. The remote is GATE_STORE_REMOTE, else the
# repository the workflow runs in, and the token is GH_TOKEN, given to git for this one command and
# never printed.
set -euo pipefail

digest=${1:?usage: store-gate-report.sh DIGEST REPORT RESULTS}
report=${2:?usage: store-gate-report.sh DIGEST REPORT RESULTS}
results=${3:?usage: store-gate-report.sh DIGEST REPORT RESULTS}
branch=gate-reports

if ! [[ $digest =~ ^[0-9a-f]{64}$ ]]; then
  echo "store-gate-report: $digest is not a sha256 digest" >&2
  exit 1
fi
if ! jq -e '.passed == true' "$report" >/dev/null 2>&1; then
  echo "store-gate-report: the report did not pass, so it is not stored" >&2
  exit 1
fi
if [[ $(jq -r '.shipped_digest // ""' "$report") != "$digest" ]]; then
  echo "store-gate-report: the report measured other shipped content than $digest" >&2
  exit 1
fi
[[ -f $results ]] || { echo "store-gate-report: there is no results file at $results" >&2; exit 1; }

remote=${GATE_STORE_REMOTE:-${GITHUB_SERVER_URL:-https://github.com}/${GITHUB_REPOSITORY:?GITHUB_REPOSITORY names the repository}.git}
authorize=()
if [[ -n ${GH_TOKEN:-} && $remote == https://* ]]; then
  authorize=(-c "http.extraheader=Authorization: basic $(printf 'x-access-token:%s' "$GH_TOKEN" | base64 | tr -d '\n')")
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git() { command git "${authorize[@]+"${authorize[@]}"}" -c user.name=github-actions -c user.email=github-actions@users.noreply.github.com "$@"; }

for attempt in 1 2 3 4 5; do
  rm -rf "$work/store"
  if git ls-remote --exit-code --heads "$remote" "$branch" >/dev/null 2>&1; then
    git clone -q --depth 1 --branch "$branch" "$remote" "$work/store"
  else
    mkdir "$work/store"
    git -C "$work/store" init -q -b "$branch"
    git -C "$work/store" remote add origin "$remote"
  fi
  mkdir -p "$work/store/reports"
  cp "$report" "$work/store/reports/$digest.json"
  cp "$results" "$work/store/reports/$digest.results.json"
  git -C "$work/store" add reports
  if git -C "$work/store" diff --cached --quiet 2>/dev/null && git -C "$work/store" rev-parse -q --verify HEAD >/dev/null; then
    echo "the gate report for $digest is already stored"
    exit 0
  fi
  git -C "$work/store" commit -q -m "gate report for $digest"
  if git -C "$work/store" push -q origin "$branch" 2>/dev/null; then
    echo "stored the gate report for $digest on $branch"
    exit 0
  fi
  echo "the push lost a race (attempt $attempt): trying again" >&2
done
echo "store-gate-report: could not push to $branch" >&2
exit 1
