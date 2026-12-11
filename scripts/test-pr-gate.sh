#!/usr/bin/env bash
# Tests for `pr-gate.sh decide` and `store-gate-report.sh`: when a pull request needs the paid
# gate, and what is written to the branch that stores its report. The repositories here are
# scratch ones, a directory stands in for the store's checkout and a bare repository for GitHub,
# so this shows the decisions and the writes, not that GitHub serves them.
# shellcheck disable=SC2046
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
gate=$here/pr-gate.sh
store_script=$here/store-gate-report.sh
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

pass() { echo "ok   $1"; }
fail() {
  echo "FAIL $1" >&2
  failures=$((failures + 1))
}
expect() { if [[ $2 -eq 0 ]]; then pass "$1"; else fail "$1"; fi; }
sum() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

repo=$scratch/repo
mkdir -p "$repo/evals/synthetic" "$repo/crates" "$repo/scripts"
cp "$here/release.sh" "$repo/scripts/release.sh"
git -C "$repo" init -q -b main
git -C "$repo" config user.name fixture
git -C "$repo" config user.email fixture@example.invalid
printf 'min_entries = 5\n' >"$repo/evals/thresholds.toml"
printf 'corpus = "synthetic"\n' >"$repo/evals/synthetic/frozen.toml"
echo one >"$repo/crates/code.rs"
commit() { git -C "$repo" add -A && git -C "$repo" commit -q -m "$1" && git -C "$repo" rev-parse HEAD; }
base=$(commit "feat: the base")

# A pull request that changes code, and one that changes only a document.
git -C "$repo" checkout -q -b code
echo two >"$repo/crates/code.rs"
code_head=$(commit "feat: change the code")
git -C "$repo" checkout -q main
git -C "$repo" checkout -q -b refactor
echo three >"$repo/crates/code.rs"
refactor_head=$(commit "refactor: rename")
git -C "$repo" checkout -q main
git -C "$repo" checkout -q -b docs
echo words >"$repo/notes.md"
docs_head=$(commit "docs: words")
git -C "$repo" checkout -q main

store=$scratch/store
mkdir -p "$store/reports"
export GATE_STORE_DIR=$store
out_file=$scratch/output

# decide <title> <head> [draft] [no-secrets] [event]: run the decision, leave its outputs in $out
# and its messages in $said.
decide() {
  : >"$out_file"
  said=$(cd "$repo" && GITHUB_OUTPUT=$out_file EVENT_NAME=${5:-pull_request} DRAFT=${3:-false} \
    NO_SECRETS=${4:-false} TITLE=$1 BASE=$base HEAD=$2 "$gate" decide 2>&1)
  code=$?
  out=$(cat "$out_file")
}
runs() { [[ $out == *"run=true"* ]]; }

decide "feat: change the code" "$code_head"
expect "a releasable pull request that changes shipped code needs the gate" $([[ $code -eq 0 ]] && runs && echo 0 || echo 1)
digest=$(cd "$repo" && scripts/release.sh shipped-digest "$code_head")
expect "the decision names the digest of the head, which the report is stored under" $([[ $out == *"digest=$digest"* ]] && echo 0 || echo 1)

decide "refactor: not a release" "$refactor_head"
expect "a pull request whose title and commits are not releasing is a no-op that passes" $([[ $code -eq 0 ]] && ! runs && [[ $out == *"run=false"* ]] && echo 0 || echo 1)
decide "feat: a title that releases" "$docs_head"
expect "a releasing pull request that changes no shipped content is a no-op that passes" $([[ $code -eq 0 ]] && ! runs && [[ $said == *"no shipped content"* ]] && echo 0 || echo 1)
decide "feat: change the code" "$code_head" true
expect "a draft pull request is not gated, and says it is when marked ready" $([[ $code -eq 0 ]] && ! runs && [[ $said == *"draft"* ]] && echo 0 || echo 1)
decide "feat: change the code" "$code_head" false false push
expect "a push is not a pull request and is a no-op" $([[ $code -eq 0 ]] && ! runs && echo 0 || echo 1)
decide "chore: tidy" "$code_head"
expect "a title that does not release is read with the commits: the commit here is a feat, so the gate is needed" $([[ $code -eq 0 ]] && runs && echo 0 || echo 1)

# credentials: a fork's or Dependabot's pull request has none
decide "feat: change the code" "$code_head" false true
expect "a releasable pull request with no credential fails, and says what to do" $([[ $code -ne 0 && $said == *"credential"* ]] && echo 0 || echo 1)
decide "docs: not a release" "$docs_head" false true
expect "a pull request with no credential that does not release passes" $([[ $code -eq 0 ]] && ! runs && echo 0 || echo 1)

# a stored report answers it
jq -n --arg d "$digest" --arg t "$(sum "$repo/evals/thresholds.toml")" --arg f "$(sum "$repo/evals/synthetic/frozen.toml")" \
  '{passed: true, shipped_digest: $d, thresholds_sha256: $t, frozen_sha256: $f, candidate_commit: "x",
    suite: {budget_usd: 8, spent_usd: 4, planned_runs: 78, completed_runs: 78, stopped_by_budget: false}}' >"$store/reports/$digest.json"
decide "feat: change the code" "$code_head"
expect "a stored passing report for the head's digest passes the pull request at no cost" $([[ $code -eq 0 ]] && ! runs && [[ $said == *"stored"* ]] && echo 0 || echo 1)
decide "feat: change the code" "$code_head" false true
expect "a stored report passes a pull request that has no credential too" $([[ $code -eq 0 ]] && ! runs && echo 0 || echo 1)
jq '.passed = false' "$store/reports/$digest.json" >"$store/t" && mv "$store/t" "$store/reports/$digest.json"
decide "feat: change the code" "$code_head"
expect "a stored report that failed does not answer it: the gate runs" $([[ $code -eq 0 ]] && runs && echo 0 || echo 1)
rm "$store/reports/$digest.json"

# ---- the store ----
remote=$scratch/remote.git
git init -q --bare -b gate-reports "$remote"
report=$scratch/report.json
results=$scratch/results.json
d1=$(printf 1 | shasum -a 256 | cut -d" " -f1)
d2=$(printf 2 | shasum -a 256 | cut -d" " -f1)
write_report() { jq -n --arg d "$1" '{passed: true, shipped_digest: $d}' >"$report"; echo '{"arms": []}' >"$results"; }
store() { (cd "$scratch" && GATE_STORE_REMOTE=$remote "$store_script" "$1" "$report" "$results" 2>&1); }
files_on_branch() { git -C "$remote" ls-tree -r --name-only gate-reports 2>/dev/null | sort | tr '\n' ' '; }

write_report "$d1"
out=$(store "$d1"); status=$?
expect "a report is stored on the branch as reports/<digest>.json and .results.json" $([[ $status -eq 0 && $(files_on_branch) == "reports/$d1.json reports/$d1.results.json " ]] && echo 0 || echo 1)
write_report "$d2"
out=$(store "$d2"); status=$?
expect "a second report is added and the first is kept, and the branch holds nothing else" $([[ $status -eq 0 && $(files_on_branch) == "reports/$d1.json reports/$d1.results.json reports/$d2.json reports/$d2.results.json " ]] && echo 0 || echo 1)
out=$(store "$d2"); status=$?
expect "storing the same report again changes nothing and succeeds" $([[ $status -eq 0 ]] && echo 0 || echo 1)
expect "the stored report reads back as it was written" $([[ $(git -C "$remote" show "gate-reports:reports/$d2.json" | jq -r .shipped_digest) == "$d2" ]] && echo 0 || echo 1)
out=$(store "$d1"); status=$?
expect "a report filed under a digest it did not measure is refused" $([[ $status -ne 0 && $out == *"measured"* ]] && echo 0 || echo 1)
jq '.passed = false' "$report" >"$scratch/r" && mv "$scratch/r" "$report"
out=$(store "$d2"); status=$?
expect "a report that did not pass is never stored" $([[ $status -ne 0 && $out == *"did not pass"* ]] && echo 0 || echo 1)
out=$(store "not-a-digest"); status=$?
expect "a name that is not a sha256 is refused" $([[ $status -ne 0 ]] && echo 0 || echo 1)

[[ $failures -eq 0 ]] || { echo "$failures failed" >&2; exit 1; }
echo "all passed"
