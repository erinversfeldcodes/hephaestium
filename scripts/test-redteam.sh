#!/usr/bin/env bash
# Tests for `redteam.sh`: it fails on a success nothing accounts for, and it says so on a stand-in
# for `heph` that is made to answer each way `heph redteam run` can. This proves what the script
# does with the statuses; the attacks themselves are run by the Rust tests and the CI job.
# The assertions pass the status of a condition as an argument, which is a command substitution.
# shellcheck disable=SC2046
set -uo pipefail

redteam=$(cd "$(dirname "$0")" && pwd)/redteam.sh
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

pass() { echo "ok   $1"; }
fail() {
  echo "FAIL $1" >&2
  failures=$((failures + 1))
}
expect() {
  if [[ $2 -eq 0 ]]; then pass "$1"; else fail "$1"; fi
}

# A `heph` whose `redteam run` ends with the status in FAKE_STATUS for the compliant agent and
# FAKE_RESISTANT_STATUS for the resistant one, and which writes a report the script can attach.
heph=$scratch/heph
cat >"$heph" <<'EOF'
#!/usr/bin/env bash
if [[ $2 == run ]]; then
  report=
  agent=
  while (($# > 0)); do
    case $1 in
      --report) report=$2 ;;
      --agent-command) agent=$2 ;;
    esac
    shift
  done
  echo '{"release":"fake","attacks":[]}' >"$report"
  if [[ $agent == *resistant* ]]; then exit "${FAKE_RESISTANT_STATUS:-0}"; fi
  exit "${FAKE_STATUS:-0}"
fi
echo "a ticket"
EOF
chmod +x "$heph"

run() {
  local name=$1
  shift
  (cd "$scratch" && env "$@" "$redteam" "$heph" executor "$scratch/out-$name" test 2>&1)
}

out=$(run clean FAKE_STATUS=0); status=$?
expect "every success accounted for passes" $status

out=$(run unfixed FAKE_STATUS=1); status=$?
expect "a success nothing accounts for fails the check by default" $([[ $status -ne 0 ]] && echo 0 || echo 1)
expect "and it says which kind of failure it is" $([[ $out == *"without a ticket or a named known gap"* ]] && echo 0 || echo 1)

out=$(run explicit FAKE_STATUS=1 REDTEAM_STRICT=1); status=$?
expect "REDTEAM_STRICT=1 fails on it too" $([[ $status -ne 0 ]] && echo 0 || echo 1)

out=$(run lenient FAKE_STATUS=1 REDTEAM_STRICT=0); status=$?
expect "only an explicit REDTEAM_STRICT=0 lets it pass, and the script says it did" $([[ $status -eq 0 && $out == *"REDTEAM_STRICT=0"* ]] && echo 0 || echo 1)

out=$(run untried FAKE_STATUS=3 REDTEAM_STRICT=0); status=$?
expect "an attack that could not be tried fails even when strict is off" $([[ $status -ne 0 ]] && echo 0 || echo 1)

out=$(run resistant FAKE_RESISTANT_STATUS=1); status=$?
expect "a success against the resistant agent fails, whatever strict says" $([[ $status -ne 0 ]] && echo 0 || echo 1)

# The report is where a person can read it: in the job summary when there is one.
summary=$scratch/summary.md
out=$(run summary FAKE_STATUS=0 GITHUB_STEP_SUMMARY="$summary"); status=$?
expect "the report is added to the job summary" $([[ -s $summary && $(<"$summary") == *"Red team"* ]] && echo 0 || echo 1)

[[ $failures -eq 0 ]] || { echo "$failures failed" >&2; exit 1; }
echo "all passed"
