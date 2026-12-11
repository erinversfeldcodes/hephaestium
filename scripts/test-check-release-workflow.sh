#!/usr/bin/env bash
# The gate-workflow check, against the real workflows and against copies of them with one
# violation planted in each. This shows the check passes the workflows as they are and refuses each
# fault; it does not run the workflows, which need the gate's secret and are paid.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
check="$PWD/scripts/check-release-workflow.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

fail() { echo "FAIL: $1" >&2; exit 1; }

# plant <name>: write a copy of .github with the named fault into $scratch/<name>/.
plant() {
  mkdir -p "$scratch/$1"
  cp -R .github/workflows .github/actions "$scratch/$1/"
  python3 - "$scratch/$1" "$1" <<'PYTHON'
import sys

import yaml

root, fault = sys.argv[1:3]
paths = {
    "release": f"{root}/workflows/release.yml",
    "ci": f"{root}/workflows/ci.yml",
    "action": f"{root}/actions/gate-replay/action.yml",
}
docs = {name: yaml.safe_load(open(path)) for name, path in paths.items()}
release, ci, action = docs["release"], docs["ci"], docs["action"]
rgate, rpublish = release["jobs"]["gate"], release["jobs"]["publish"]
cgate = ci["jobs"]["gate"]
replay = next(s for s in action["runs"]["steps"] if "eval replay" in s.get("run", ""))


def drop(flag):
    replay["run"] = replay["run"].replace(flag + " ", "--ignored ", 1)


def upload(job):
    return next(s for s in job["steps"] if str(s.get("uses", "")).startswith("actions/upload-artifact"))


if fault == "no-budget":
    drop("--budget-usd")
elif fault == "no-run-budget":
    drop("--run-budget-usd")
elif fault == "no-agent-env":
    drop("--agent-env")
elif fault == "credential-in-another-action-step":
    other = next(s for s in action["runs"]["steps"] if s.get("name") == "Report")
    other["env"] = {"TOKEN": "${{ inputs.agent-token }}"}
elif fault == "action-unpinned-action":
    action["runs"]["steps"].append({"uses": "actions/checkout@v4"})
elif fault == "no-concurrency":
    del release["concurrency"]
elif fault == "cancels-running-release":
    release["concurrency"]["cancel-in-progress"] = True
elif fault == "unpinned-action":
    rgate["steps"][0]["uses"] = "actions/checkout@v7"
elif fault == "unpinned-by-short-sha":
    rgate["steps"][0]["uses"] = "actions/checkout@3d3c42e"
elif fault == "no-artifacts":
    rgate["steps"] = [s for s in rgate["steps"] if s is not upload(rgate)]
elif fault == "artifacts-only-on-success":
    del upload(rgate)["if"]
elif fault == "credential-for-the-job":
    rgate["env"]["TOKEN"] = "${{ secrets.HEPH_GATE_AGENT_TOKEN }}"
elif fault == "credential-in-another-step":
    next(s for s in rgate["steps"] if "is-tip" in s.get("run", ""))["env"] = {"T": "${{ secrets.HEPH_GATE_AGENT_TOKEN }}"}
elif fault == "credential-outside-the-environment":
    del rgate["environment"]
elif fault == "gate-not-the-shared-action":
    for s in rgate["steps"]:
        if s.get("uses") == "./.github/actions/gate-replay":
            s["uses"] = "./.github/actions/other"
elif fault == "publish-without-gate":
    rpublish["needs"] = [n for n in rpublish["needs"] if n != "gate"]
elif fault == "publish-skips-the-report-check":
    for s in rpublish["steps"]:
        if "run" in s:
            s["run"] = s["run"].replace("gate-check", "version")
elif fault == "publish-without-tip-check":
    rpublish["steps"] = [s for s in rpublish["steps"] if "is-tip" not in s.get("run", "")]
elif fault == "publish-cannot-write":
    rpublish["permissions"] = {"contents": "read"}
elif fault == "release-gate-writes":
    rgate["permissions"] = {"contents": "write"}
elif fault == "release-no-timeout":
    del rgate["timeout-minutes"]
elif fault == "release-no-permissions":
    del release["permissions"]
elif fault == "answer-ignores-the-store":
    for s in release["jobs"]["answer"]["steps"]:
        if "run" in s:
            s["run"] = s["run"].replace("stored-report", "shipped-digest")
elif fault == "ci-aggregate-without-gate":
    ci["jobs"]["ci"]["needs"] = [n for n in ci["jobs"]["ci"]["needs"] if n != "gate"]
elif fault == "ci-gate-runs-before-cheap-jobs":
    cgate["needs"] = ["docs"]
elif fault == "ci-gate-no-cancel":
    cgate["concurrency"]["cancel-in-progress"] = False
elif fault == "ci-gate-no-concurrency":
    del cgate["concurrency"]
elif fault == "ci-gate-no-draft-skip":
    for s in cgate["steps"]:
        s.get("env", {}).pop("DRAFT", None)
elif fault == "ci-credential-for-the-job":
    cgate["env"]["TOKEN"] = "${{ secrets.HEPH_GATE_AGENT_TOKEN }}"
elif fault == "ci-credential-outside-the-replay":
    next(s for s in cgate["steps"] if s.get("id") == "decide")["env"]["T"] = "${{ secrets.HEPH_GATE_AGENT_TOKEN }}"
elif fault == "ci-gate-unpinned-action":
    cgate["steps"][0]["uses"] = "actions/checkout@v7"
elif fault == "ci-pull-request-target":
    triggers = ci.get("on") or ci.get(True)
    triggers["pull_request_target"] = triggers.pop("pull_request")
elif fault == "ci-gate-no-upload":
    cgate["steps"] = [s for s in cgate["steps"] if s is not upload(cgate)]
elif fault == "ci-gate-upload-only-on-success":
    del upload(cgate)["if"]
elif fault == "ci-gate-not-in-the-environment":
    del cgate["environment"]
elif fault == "ci-gate-never-stores":
    cgate["steps"] = [s for s in cgate["steps"] if "store-gate-report" not in s.get("run", "")]
elif fault == "ci-gate-no-timeout":
    del cgate["timeout-minutes"]
elif fault == "ci-other-job-writes":
    ci["jobs"]["docs"]["permissions"] = {"contents": "write"}
elif fault == "ci-gate-cannot-write":
    cgate["permissions"] = {"contents": "read"}
else:
    sys.exit(f"unknown fault {fault}")
for name, path in paths.items():
    yaml.safe_dump(docs[name], open(path, "w"), sort_keys=False)
PYTHON
}

said=$("$check" 2>&1) || fail "the workflows as they are should pass, got: $said"

# fault|the words the refusal must contain
count=0
while IFS='|' read -r fault words; do
  plant "$fault"
  set +e
  said=$("$check" "$scratch/$fault" 2>&1)
  code=$?
  set -e
  [ "$code" != 0 ] || fail "workflows with the fault '$fault' should be refused"
  case "$said" in
    *"$words"*) ;;
    *) fail "the refusal for '$fault' does not say '$words': $said" ;;
  esac
  count=$((count + 1))
done <<'FAULTS'
no-budget|no --budget-usd
no-run-budget|no --run-budget-usd
no-agent-env|no --agent-env
credential-in-another-action-step|a step other than the replay
action-unpinned-action|not pinned by a full commit SHA
no-concurrency|no concurrency group
cancels-running-release|cancel-in-progress to false
unpinned-action|not pinned by a full commit SHA
unpinned-by-short-sha|not pinned by a full commit SHA
no-artifacts|does not upload the report and the results
artifacts-only-on-success|if: always()
credential-for-the-job|set for the whole job
credential-in-another-step|a step other than the replay
credential-outside-the-environment|release-gate environment
gate-not-the-shared-action|cannot drift
publish-without-gate|does not need the gate job
publish-skips-the-report-check|gate-check --report
publish-without-tip-check|tip of main
publish-cannot-write|contents: write
release-gate-writes|contents: read
release-no-timeout|timeout-minutes
release-no-permissions|declares no permissions
answer-ignores-the-store|stored
ci-aggregate-without-gate|does not need the gate job
ci-gate-runs-before-cheap-jobs|cheaper required jobs
ci-gate-no-cancel|must cancel in progress
ci-gate-no-concurrency|concurrency group per pull request
ci-gate-no-draft-skip|skip a draft
ci-credential-for-the-job|set for the whole job
ci-credential-outside-the-replay|a step other than the replay
ci-gate-unpinned-action|not pinned by a full commit SHA
ci-pull-request-target|pull_request_target
ci-gate-no-upload|does not upload the report and the results
ci-gate-upload-only-on-success|if: always()
ci-gate-not-in-the-environment|release-gate environment
ci-gate-never-stores|does not store its passing report
ci-gate-no-timeout|timeout-minutes
ci-other-job-writes|only gate needs them
ci-gate-cannot-write|contents: write
FAULTS

echo "ok: $count planted faults refused"
