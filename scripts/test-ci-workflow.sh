#!/usr/bin/env bash
# What the CI workflow does with an edit to a pull request's title or description.
#
# A revision pushes and then edits the pull request, a few seconds apart, so two runs start for
# one commit. The edit has to be checked (the title and the description are linted, and a
# description may carry agent attribution), but it must neither cancel the run on the new code
# nor repeat it. So an edit has a concurrency group of its own, runs only the job that reads the
# text, and the gate accepts the jobs it skipped for that reason and no others.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
exec python3 - "${1:-.github/workflows/ci.yml}" <<'PYTHON'
import sys
import yaml

workflow = yaml.safe_load(open(sys.argv[1]))
failures = []

# The only job that reads the text of the pull request, and the gate that reports on the others.
reads_the_text = {"commits"}
gate = "ci"
# Left out of the rule: the preview names its own, and the gate is told to run always.
own_rule = {"deploy-preview"}

group = workflow["concurrency"]["group"]
if "edited" not in group:
    failures.append(f"an edit shares the concurrency group of the code runs: {group}")

for name, job in workflow["jobs"].items():
    if name in reads_the_text or name == gate or name in own_rule:
        continue
    condition = str(job.get("if", ""))
    if "edited" not in condition:
        failures.append(f"{name} runs again for an edit, which changes nothing it reads")

if "edited" in str(workflow["jobs"]["commits"].get("if", "")):
    failures.append("commits is skipped for an edit, which is what it reads")

script = "\n".join(str(step.get("run", "")) for step in workflow["jobs"][gate]["steps"])
env = {k: str(v) for step in workflow["jobs"][gate]["steps"] for k, v in step.get("env", {}).items()}
if "skipped" not in script:
    failures.append("the gate fails the jobs an edit skips")
# A skipped job is accepted only where the event is an edit: the line that accepts it names it.
for line in script.splitlines():
    if "skipped" in line and "edited" not in line and "ACTION" not in line:
        failures.append(f"the gate accepts a skipped job whatever the event was: {line.strip()}")
if not any("event.action" in v for v in env.values()):
    failures.append("the gate is not told what the event was")

if failures:
    print("\n".join(failures), file=sys.stderr)
    sys.exit(1)
print("an edit has its own group, runs only what reads the text, and the gate accepts only that")
PYTHON
