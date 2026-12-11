#!/usr/bin/env bash
# The worker images workflow check, against the real workflow and against copies of it with one
# violation planted in each. This shows the check passes the workflow as it is and refuses each
# fault; it does not run the workflow, which needs GitHub and a published release.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
check="$PWD/scripts/check-worker-images-workflow.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

fail() { echo "FAIL: $1" >&2; exit 1; }

# plant <name>: write a copy of .github/workflows with the named fault into $scratch/<name>/.
plant() {
  mkdir -p "$scratch/$1/workflows"
  cp .github/workflows/worker-images.yml "$scratch/$1/workflows/"
  python3 - "$scratch/$1/workflows/worker-images.yml" "$1" <<'PYTHON'
import sys

import yaml

path, fault = sys.argv[1:3]
workflow = yaml.safe_load(open(path))
jobs = workflow["jobs"]
build, push = jobs["build"], jobs["push"]


def step(job, word):
    return next(s for s in job["steps"] if word in s.get("run", ""))


if fault == "push-without-the-test":
    build["steps"] = [s for s in build["steps"] if "test-worker-image.sh" not in s.get("run", "")]
elif fault == "test-after-keeping-the-images":
    test = step(build, "test-worker-image.sh")
    build["steps"].remove(test)
    build["steps"].append(test)
elif fault == "test-rebuilds":
    test = step(build, "test-worker-image.sh")
    test["run"] = test["run"].replace(" --skip-build", "")
elif fault == "test-failure-ignored":
    step(build, "test-worker-image.sh")["continue-on-error"] = True
elif fault == "push-does-not-need-build":
    push["needs"] = ["plan"]
elif fault == "push-from-the-build-job":
    build["steps"].append({"name": "Push early", "run": "docker push ghcr.io/erinversfeldcodes/heph-worker:1.0.0"})
elif fault == "manifest-from-the-plan-job":
    jobs["plan"]["steps"].append({"name": "Manifest", "run": "docker buildx imagetools create --tag x y z"})
elif fault == "packages-write-outside-the-push-job":
    build["permissions"] = {"contents": "read", "packages": "write"}
elif fault == "workflow-writes":
    workflow["permissions"] = {"contents": "read", "packages": "write"}
elif fault == "no-permissions":
    del workflow["permissions"]
elif fault == "push-cannot-write-packages":
    push["permissions"] = {"contents": "write"}
elif fault == "push-cannot-write-the-notes":
    push["permissions"] = {"packages": "write"}
elif fault == "unpinned-action":
    build["steps"][0]["uses"] = "actions/checkout@v7"
elif fault == "unpinned-by-short-sha":
    push["steps"][0]["uses"] = "actions/download-artifact@9000827"
elif fault == "latest-tag":
    step(push, "docker push")["run"] += '\ndocker buildx imagetools create --tag "$image:latest" "$image:$VERSION"\n'
elif fault == "no-timeout":
    del build["timeout-minutes"]
elif fault == "login-in-the-build-job":
    build["steps"].insert(1, {"name": "Log in", "run": 'echo "$T" | docker login ghcr.io -u me --password-stdin'})
elif fault == "login-in-a-step-that-does-not-push":
    push["steps"].insert(0, {"name": "Log in", "run": 'echo "$T" | docker login ghcr.io -u me --password-stdin'})
    step(push, "docker push")["run"] = step(push, "docker push")["run"].replace("docker login", "true")
elif fault == "token-for-the-whole-job":
    push["env"]["GH_TOKEN"] = "${{ github.token }}"
elif fault == "token-for-the-whole-workflow":
    workflow["env"]["GH_TOKEN"] = "${{ secrets.GITHUB_TOKEN }}"
elif fault == "hook-from-source":
    build_step = step(build, "build-worker-image.sh")
    build_step["run"] = build_step["run"].replace("--hook-from release", "--hook-from source")
elif fault == "no-concurrency":
    del workflow["concurrency"]
elif fault == "cancels-a-running-push":
    workflow["concurrency"]["cancel-in-progress"] = True
elif fault == "started-by-a-pull-request":
    (workflow.get("on") or workflow.get(True))["pull_request"] = {}
elif fault == "not-started-by-the-release":
    (workflow.get("on") or workflow.get(True)).pop("workflow_run")
elif fault == "no-dispatch-version":
    (workflow.get("on") or workflow.get(True))["workflow_dispatch"] = {}
elif fault == "arm-on-the-wrong-runner":
    for entry in build["strategy"]["matrix"]["include"]:
        if entry["arch"] == "arm64":
            entry["os"] = "ubuntu-latest"
elif fault == "digest-not-in-the-notes":
    notes = step(push, "gh release edit")
    notes["run"] = notes["run"].replace("gh release edit", "gh release view")
elif fault == "digest-not-read":
    push_step = step(push, "docker push")
    push_step["run"] = push_step["run"].replace("imagetools inspect", "imagetools create")
else:
    sys.exit(f"unknown fault {fault}")
yaml.safe_dump(workflow, open(path, "w"), sort_keys=False)
PYTHON
}

said=$("$check" 2>&1) || fail "the workflow as it is should pass, got: $said"

# fault|the words the refusal must contain
count=0
while IFS='|' read -r fault words; do
  plant "$fault"
  set +e
  said=$("$check" "$scratch/$fault" 2>&1)
  code=$?
  set -e
  [ "$code" != 0 ] || fail "a workflow with the fault '$fault' should be refused"
  case "$said" in
    *"$words"*) ;;
    *) fail "the refusal for '$fault' does not say '$words': $said" ;;
  esac
  count=$((count + 1))
done <<'FAULTS'
push-without-the-test|does not run scripts/test-worker-image.sh
test-after-keeping-the-images|then run scripts/test-worker-image.sh
test-rebuilds|--skip-build
test-failure-ignored|continue-on-error
push-does-not-need-build|without the test
push-from-the-build-job|only the push job may
manifest-from-the-plan-job|only the push job may
packages-write-outside-the-push-job|only the push job needs
workflow-writes|every job
no-permissions|declares no permissions
push-cannot-write-packages|packages: write
push-cannot-write-the-notes|contents: write
unpinned-action|not pinned by a full commit SHA
unpinned-by-short-sha|not pinned by a full commit SHA
latest-tag|`latest` tag
no-timeout|no timeout-minutes
login-in-the-build-job|outside the push job
login-in-a-step-that-does-not-push|in a step that does not push
token-for-the-whole-job|whole job
token-for-the-whole-workflow|whole workflow
hook-from-source|--hook-from release
no-concurrency|concurrency group per version
cancels-a-running-push|cancel-in-progress to false
started-by-a-pull-request|only a finished release run or a person
not-started-by-the-release|release workflow completes
no-dispatch-version|input `version`
arm-on-the-wrong-runner|ubuntu-24.04-arm
digest-not-in-the-notes|release notes
digest-not-read|digest of each pushed image
FAULTS

echo "ok: $count planted faults refused"
