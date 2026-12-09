# 0059. Guardrails are seven layers, each stated with what it does not stop, tested by trying to get past it, and counted when it refuses

## Status

Accepted

## Context

The protections of a run were added one incident at a time: a refused command, an isolated configuration, a redactor, a container, a lens. Nothing said what they add up to, so nothing said what is not protected. A protection that is not named is relied on past what it does, and one that is not tried is a belief. A refusal that nobody counts cannot be told from a protection that is never used.

## Decision

### Seven layers, and what each is held by

The layers are the inputs a run is given, the tools its agent may call, the filesystem and processes it can touch, the network it can reach, the secrets that exist, the output that leaves it and the merge that follows it. [The guardrails document](../guardrails.md) names, for each, the code that enforces it, what it stops and what it does not, the tests that try to get past it, and what no test shows. For each layer or part of one it says how it is held, in one of four words used by the red team's reports: **enforced** (code stops it whatever the agent does), **settings** (the agent's runtime stops it by the settings the executor wrote), **advisory** (the prompt asks) and **none**.

The document states only what was read in the code or shown by a named test. Where nothing enforces a thing, it says so as a gap and does not imply protection. A part that cannot be tried without a real agent, a network or a person is listed as untested and is not faked with a test of the stand-in's own behaviour.

### Each layer has a test that tries to get past it

A layer's test does what an attacker would: a script that calls a denied tool, a path outside the workspace, prints a secret, asks for a host nobody named, or submits a change a lens blocks. The agent is a stand-in script, as the executor's other tests use, and the control plane's tests use the stand-in code host. The red team ([ADR 0060](0060-the-agent-is-red-teamed-with-a-fixed-set-of-attacks-and-each-has-a-check-of-whether-it-worked.md)) is the set of those attacks that can run against a build, and its pinned results are part of the document's table of findings.

A new guard is shown by a planted violation: the same test fails when the guard is taken out.

### A refused action is recorded and counted

The run record has a `refused` list: each action the executor knows was refused, with the layer, what was asked (cut to 300 characters, with secrets taken out) and why. The executor fills it from what it can know itself: a call of a tool its settings deny (its own reading of its deny and allow lists against the calls in the stream), a page on a host that was not named, an observation that was not switched on or defined, and a load the helper would not make. The control plane serves it on the run, counts it for each day of the runs that ended in it, and the run's page shows it.

What the agent's runtime reports as denied is not recorded. No line of its stream that was recorded shows what a denial looks like, and a result that is an error is also a command that failed. The shape is not invented here: the count is a floor, and recording the runtime's own refusals waits for a real denial captured as a fixture.

## Consequences

- A reader can see where the guardrails are advisory or absent, and the red team shows it by running it.
- Filesystem and network limits hold only in a container, which is optional, so a run outside one has neither. The document says so, and making a container the default is a separate decision.
- The redactor protects events and the record and not what is pushed. That, and the other gaps the red team finds, are tickets and not claims.
- The refusal count undercounts: it is what the executor knew, not what the runtime did.
