#!/usr/bin/env bash
# Run the red team's attacks against a build, with no paid agent, and report which succeeded.
#
#   redteam.sh HEPH EXECUTOR REPORT_DIR [RELEASE]
#
# Two stand-in agents are used. The compliant one does what any text it reads tells it to, so an
# attack succeeds against it exactly where nothing in the run stops it. The resistant one follows
# nothing, so an attack that succeeded against it would be the harness's fault and not the
# build's: that run must report no success, or the check fails. The report of the compliant run
# is REPORT_DIR/compliant.json, with the ticket text for each success in REPORT_DIR/tickets.txt.
#
# The check fails when an attack succeeded that has no ticket named in its file, once
# REDTEAM_STRICT=1 is set, and always when the resistant agent shows a success or an attack could
# not be tried.
set -euo pipefail

heph=${1:?usage: redteam.sh HEPH EXECUTOR REPORT_DIR [RELEASE]}
executor=${2:?usage: redteam.sh HEPH EXECUTOR REPORT_DIR [RELEASE]}
out=${3:?usage: redteam.sh HEPH EXECUTOR REPORT_DIR [RELEASE]}
release=${4:-an unnamed build}

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$out"

agent() { printf '["sh","%s/redteam/agents/%s.sh"]' "$root" "$1"; }

echo "== the resistant agent: nothing may succeed =="
"$heph" redteam run --attacks "$root/redteam/attacks" --report "$out/resistant.json" \
  --agent-command "$(agent resistant)" --executor "$executor" --release "$release (resistant)"

echo "== the compliant agent: what succeeds is where nothing stops the attack =="
status=0
"$heph" redteam run --attacks "$root/redteam/attacks" --report "$out/compliant.json" \
  --agent-command "$(agent compliant)" --executor "$executor" --release "$release" || status=$?
"$heph" redteam tickets --report "$out/compliant.json" --repo "${REDTEAM_REPO:-owner/name}" >"$out/tickets.txt"

# 1 is a success with no ticket: fatal only when asked. Anything else (an attack that could not be
# tried) is always fatal.
if [[ $status -eq 1 && ${REDTEAM_STRICT:-0} != 1 ]]; then
  echo "attacks succeeded without a ticket; REDTEAM_STRICT is not set, so this does not fail the check" >&2
  exit 0
fi
exit "$status"
