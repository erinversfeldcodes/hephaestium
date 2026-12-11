#!/usr/bin/env bash
# What the CI workflows do with an edit to a pull request's title or description.
#
# A revision pushes and then edits the pull request, a few seconds apart. The edit has to be
# checked (the title and the description are linted, and a description may carry agent
# attribution), but it must neither cancel the run on the new code nor repeat it. So an edit
# starts no run of ci.yml, and pull-request-text.yml reads the text and nothing else.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
exec python3 - "${1:-.github/workflows}" <<'PYTHON'
import sys
import yaml

directory = sys.argv[1]
ci = yaml.safe_load(open(f"{directory}/ci.yml"))
text = yaml.safe_load(open(f"{directory}/pull-request-text.yml"))
failures = []

# PyYAML reads the key `on` as the boolean True.
def triggers(workflow):
    return (workflow.get("on") or workflow.get(True))["pull_request"]["types"]

if "edited" in triggers(ci):
    failures.append("an edit starts a run of the code's checks")
if not {"edited", "opened"} <= set(triggers(text)):
    failures.append("an edit or an opening does not start the check of the text")
if "edited" in str(ci["concurrency"]["group"]):
    failures.append("ci.yml names an edit in its concurrency group, which it no longer sees")

# The text is read by the job that is there to read it, and by no other.
steps = "\n".join(str(step.get("run", "")) for job in text["jobs"].values() for step in job["steps"])
for needed in ("release.sh lint", "release.sh attribution"):
    if needed not in steps:
        failures.append(f"the check of the text does not run `{needed}`")
if "pull_request.title" in str(ci["jobs"]["commits"]) or "pull_request.body" in str(ci["jobs"]["commits"]):
    failures.append("ci.yml still reads the title or the description")

# No job of ci.yml is skipped for an event, and the gate accepts nothing but success.
for name, job in ci["jobs"].items():
    if "edited" in str(job.get("if", "")):
        failures.append(f"{name} still names an edit")
gate = "\n".join(str(step.get("run", "")) for step in ci["jobs"]["ci"]["steps"])
if "skipped" in gate:
    failures.append("the gate accepts a skipped job")

# The evaluation gate is a condition of the merge: the aggregate waits for it, and a draft that is
# marked ready starts a run.
if "gate" not in ci["jobs"]["ci"]["needs"]:
    failures.append("the `ci` aggregate does not need the gate, so a merge is not blocked while it is red")
if "ready_for_review" not in triggers(ci):
    failures.append("marking a draft ready starts no run, so its gate would never run")

if failures:
    print("\n".join(failures), file=sys.stderr)
    sys.exit(1)
print("an edit starts no run of the code's checks, and its text is read by a workflow of its own")
PYTHON
