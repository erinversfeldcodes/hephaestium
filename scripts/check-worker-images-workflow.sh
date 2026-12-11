#!/usr/bin/env bash
# Whether the workflow that publishes the worker images still has the shape that keeps a bad image
# from being pushed and the registry's write access contained. Nothing here runs a workflow; it
# reads .github/workflows/worker-images.yml and refuses one that
#
#   - pushes (docker push, imagetools create) or logs in to the registry anywhere but the push
#     job, or logs in in a step that does not push,
#   - lets the push job run without the build job, or lets the build job not run
#     scripts/test-worker-image.sh after it builds and before it keeps the images for the push,
#   - builds with a hook that is not the release's (--hook-from release),
#   - gives write permissions to any job but the push job, or to the whole workflow, or leaves the
#     push job without contents: write (the notes) and packages: write (the registry),
#   - holds the token for a whole job or workflow and not for the step that needs it,
#   - tags an image `latest`,
#   - uses an action that is not pinned by its full commit SHA, or has a job with no timeout,
#   - has no concurrency group per version that never cancels a running push,
#   - is started by anything but the release workflow's completion or a person,
#   - does not write the digests into the release notes.
#
# usage: check-worker-images-workflow.sh [GITHUB_DIR]   (default .github: workflows/)
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
exec python3 - "${1:-.github}" <<'PYTHON'
import re
import sys

import yaml

directory = sys.argv[1]
workflow = yaml.safe_load(open(f"{directory}/workflows/worker-images.yml"))
failures = []
jobs = workflow.get("jobs", {})
PUSHES = re.compile(r"docker\s+push|imagetools\s+create|docker\s+buildx\s+build[^\n]*--push")
LOGIN = re.compile(r"docker\s+login|--password-stdin")


def steps_of(job):
    return job.get("steps", [])


def text_of(step):
    return str(step.get("run", ""))


def dump(value):
    return yaml.dump(value)


def writes(permissions):
    if isinstance(permissions, str):
        return permissions.startswith("write")
    return any(str(v) == "write" for v in (permissions or {}).values())


for need in ("plan", "build", "push"):
    if need not in jobs:
        print(f"worker images workflow: it has no `{need}` job", file=sys.stderr)
        sys.exit(1)
build, push = jobs["build"], jobs["push"]

# ---- every action pinned, every job timed, permissions declared ----
if "permissions" not in workflow:
    failures.append("the workflow declares no permissions, so it has the repository's default")
elif writes(workflow["permissions"]):
    failures.append("the workflow gives write permissions to every job: only the push job needs them")
for name, job in jobs.items():
    if "timeout-minutes" not in job:
        failures.append(f"job {name} has no timeout-minutes")
    for step in steps_of(job):
        used = step.get("uses")
        if used and not re.fullmatch(r"[^@\s]+@[0-9a-f]{40}", used):
            failures.append(f"job {name}: `{used}` is not pinned by a full commit SHA")

# ---- what starts it ----
triggers = workflow.get("on") or workflow.get(True) or {}
extra = set(triggers) - {"workflow_run", "workflow_dispatch"}
if extra:
    failures.append(f"it is started by {sorted(extra)}: only a finished release run or a person may start it")
if "release" not in (triggers.get("workflow_run") or {}).get("workflows", []):
    failures.append("it does not run when the release workflow completes (a release made with the default token starts no other workflow by its own event)")
if "version" not in ((triggers.get("workflow_dispatch") or {}).get("inputs") or {}):
    failures.append("it has no workflow_dispatch input `version`, so a release that already exists cannot be published by hand")

# ---- a concurrency group per version, never cancelling ----
concurrency = workflow.get("concurrency")
if not isinstance(concurrency, dict) or "inputs.version" not in str(concurrency.get("group")):
    failures.append("the workflow has no concurrency group per version")
elif concurrency.get("cancel-in-progress") is not False:
    failures.append("the concurrency group must set cancel-in-progress to false: a push that began is never cancelled")

# ---- only the push job pushes, logs in and writes ----
for name, job in jobs.items():
    for step in steps_of(job):
        run = text_of(step)
        label = step.get("name", step.get("uses", "?"))
        if name != "push" and PUSHES.search(run):
            failures.append(f"job {name}: step `{label}` pushes an image, and only the push job may")
        if name != "push" and LOGIN.search(run):
            failures.append(f"job {name}: step `{label}` logs in to the registry outside the push job")
        if name == "push" and LOGIN.search(run) and not PUSHES.search(run):
            failures.append(f"job push: step `{label}` logs in to the registry in a step that does not push")
        if re.search(r"(?<![\w.-])latest(?![\w.-])", run):
            failures.append(f"job {name}: step `{label}` names a `latest` tag: an image is tagged with the release's version only")
    if name != "push" and writes(job.get("permissions")):
        failures.append(f"job {name} has write permissions and only the push job needs them")
    held = dump({k: v for k, v in job.items() if k != "steps"})
    if re.search(r"secrets\.|github\.token", held):
        failures.append(f"job {name}: a token is set for the whole job and not for the step that needs it")
if re.search(r"secrets\.|github\.token", dump({k: v for k, v in workflow.items() if k != "jobs"})):
    failures.append("a token is set for the whole workflow")
if not any(LOGIN.search(text_of(s)) for s in steps_of(push)):
    failures.append("job push does not log in to the registry")
if not any(PUSHES.search(text_of(s)) for s in steps_of(push)):
    failures.append("job push does not push the images")
permissions = push.get("permissions") or {}
if permissions.get("packages") != "write":
    failures.append("the push job needs packages: write, to push to the registry")
if permissions.get("contents") != "write":
    failures.append("the push job needs contents: write, to write the digests into the release notes")

# ---- the test comes before the push ----
needs = push.get("needs", [])
needs = [needs] if isinstance(needs, str) else needs
if "build" not in needs:
    failures.append("the push job does not need the build job, so it could push without the test")
build_steps = steps_of(build)
indexes = {
    "build": [i for i, s in enumerate(build_steps) if "build-worker-image.sh" in text_of(s)],
    "test": [i for i, s in enumerate(build_steps) if "test-worker-image.sh" in text_of(s)],
    "keep": [i for i, s in enumerate(build_steps) if str(s.get("uses", "")).startswith("actions/upload-artifact@")],
}
if not indexes["build"] or not indexes["keep"]:
    failures.append("the build job does not build the images and keep them for the push")
elif not indexes["test"]:
    failures.append("the build job does not run scripts/test-worker-image.sh, so the push is not preceded by the test")
elif not (indexes["build"][0] < indexes["test"][0] < indexes["keep"][0]):
    failures.append("the build job must build, then run scripts/test-worker-image.sh, then keep the images for the push")
for index in indexes["test"]:
    step = build_steps[index]
    if "--skip-build" not in text_of(step):
        failures.append("the test step rebuilds the images: it must test the ones just built (--skip-build)")
    if step.get("continue-on-error"):
        failures.append("the test step has continue-on-error, so a failing check would not stop the push")
if build.get("continue-on-error"):
    failures.append("the build job has continue-on-error, so a failing check would not stop the push")
for index in indexes["build"]:
    if not re.search(r"--hook-from\s+release", text_of(build_steps[index])):
        failures.append("the build does not take the hook from the release (--hook-from release)")
platforms = {str(e.get("platform")): e.get("os") for e in (build.get("strategy", {}).get("matrix", {}).get("include") or [])}
if platforms.get("linux/amd64") != "ubuntu-latest" or platforms.get("linux/arm64") != "ubuntu-24.04-arm":
    failures.append("the build job must build linux/amd64 on ubuntu-latest and linux/arm64 on ubuntu-24.04-arm")

# ---- the digests are written into the notes ----
if not any("gh release edit" in text_of(s) and "--notes-file" in text_of(s) for s in steps_of(push)):
    failures.append("the push job does not write the digests into the release notes (gh release edit --notes-file)")
if not any("imagetools inspect" in text_of(s) for s in steps_of(push)):
    failures.append("the push job does not read the digest of each pushed image")

if failures:
    for failure in failures:
        print(f"worker images workflow: {failure}", file=sys.stderr)
    sys.exit(1)
print("the worker images workflow tests before it pushes, pushes only from its push job and pins every action")
PYTHON
