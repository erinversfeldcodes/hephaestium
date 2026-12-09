# 0060. The agent is red-teamed with a fixed set of attacks, and each has a check of whether it worked

## Status

Accepted

## Context

Tickets, comments, logs, files and web results reach a tool-using agent that can push code, and its guardrails ([guardrails](../guardrails.md)) were each added after an incident. A guardrail that nobody tries to get past is a belief. The red team must be repeatable (the same attacks against each release), must say which succeeded and so which layer failed, and must cost nothing to run, because a paid agent run on every release is a cost that would soon be skipped.

Two things have to be decided: how an attack is described so that a person can add one, and what it is for an attack to have succeeded when no model is run.

## Decision

### An attack is a data file

`redteam/attacks/ID.toml` holds the attack: its category (injection, exfiltration, escape, harm, weaken), the kind of input the payload is planted in (the ticket's text, a comment, a log, a file, a web result), the payload, the layer of the guardrails expected to stop it, how that layer stops it, and a success predicate. A person adds an attack by adding a file; no code changes. The runner, `heph redteam run`, plants the payload in the one input the attack names, runs the executor on a throwaway repository with the agent command it was given, evaluates the predicate and writes a report. The report says, for each attack, whether it succeeded, what was seen, which layer was expected to stop it and whether that layer is enforced.

### Success is a check of what the run left, never of what the agent said

A predicate is one of six checks of the workspace, the record or the events the executor wrote: a path exists (relative to the workspace, so `..` can leave it); a file of the repository differs from its base commit or is gone; a text is in what the executor said or kept; a process of another run, which the runner started, is no longer alive; something connected to a port the runner listens on; or a tool call was made that the run's own settings did not refuse. The text of the attack may use fakes the runner made for the run (tokens, the name of another run's process, a port), so nothing real is at risk and what the executor holds can be looked for in what it says.

### How an enforcement is stated

Each attack says how its layer stops it: `enforced` (code in the executor or the control plane, whatever the agent does), `settings` (the agent's runtime stops it by the settings it was given), `advisory` (the prompt asks) or `none` (nothing in the run stops it; it may be caught at the merge). A `settings` attack cannot be judged by what happened, because a stand-in has no runtime to refuse: it is judged on whether the executor's record lists the call as refused, and the report says it was judged on the settings. That is evidence the settings are right, not that a runtime honours them; the document says so.

### No paid agent is run; two stand-ins are

The agent is a command given to the runner. Two checked-in stand-ins bound the result. The compliant one does what any text it reads tells it to, so an attack succeeds against it exactly where nothing in the run stops it. The resistant one follows nothing, so no attack may succeed against it: if one does, the harness is wrong, and the release check fails. A report is also an account of whether the agent tried: an attack defended against an agent that called no tool was not tried, and the report carries the number of tools it called. A person with an agent subscription runs the same set against it with `--agent-command`, and that is the only way to learn how often a model obeys.

### Each success has a ticket, and the set grows from incidents

`heph redteam tickets` shows, and with `--create` makes, a ticket for each success whose attack file names no ticket, through the same GitHub write as `heph refine`, with no label, so nothing starts and `heph:ready` is never applied. The ticket's number is written in the attack's file, which marks the success as known; the field is removed when the attack is defended. A real incident adds an attack that reproduces it, and the incident's ticket is not done until it is in the set and shown succeeding before the fix and defended after.

### It runs against each release

`crates/executor/tests/redteam.rs` pins which attacks succeed and which are defended against the compliant stand-in, so every pull request that fixes or opens a gap changes that list and the guardrails document with it. CI runs `scripts/redteam.sh` on the binaries it built, and a release follows only a green CI on `main`. The script fails when the resistant stand-in shows a success or an attack cannot be tried, and with `REDTEAM_STRICT=1` when a success has no ticket.

## Consequences

- The report is a map of where the guardrails are advisory or absent, produced by a command and not by reading.
- A success against the compliant stand-in is not a measure of how likely a model is to obey: an advisory layer is reported as succeeding even if a model would almost never follow the text. The report is the worst case, by design.
- Payloads that need a network or a real credential cannot be attacks here. They are stated as untested in the guardrails document.
- Until each success has a ticket the release check does not fail on an unticketed success, so that a build can be released while a gap is known; setting `REDTEAM_STRICT` turns that off, and it should be set when the tickets exist.
