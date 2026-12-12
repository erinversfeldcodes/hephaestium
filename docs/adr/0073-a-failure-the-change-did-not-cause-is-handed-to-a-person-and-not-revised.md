# 0073. A failure the change did not cause is handed to a person and not revised, and what is handed over is brought up to date first

## Status

Accepted. Superseded in part by [0082](0082-a-deployed-app-that-runs-out-of-memory-under-its-own-suite-is-revised-for-not-handed-over.md): the last decision, on a failure the job's own output attributes to the environment, no longer holds for the machine that runs the deployed app under test. A runner's own failure is still handed to a person.

## Context

[ADR 0024](0024-a-failing-check-is-investigated-and-fixed-or-the-ticket-is-blocked.md) says a failing check is revised, with a cancelled one re-run. The first unattended soak showed five places where that spends revisions on a fault the change did not cause, or leaves the person who is asked to decide with something they cannot merge:

- A check whose job reached its own time limit ends `failure`, not `cancelled`; its log's last line is `##[error]The operation was canceled.`. It was revised three times with nothing to change.
- Checks that were already red on the base branch were revised for.
- A revision that pushed nothing was followed by another.
- A pull request handed to a person while behind its base could not be merged under a rule that a branch be current, because only a green one was brought up to date.
- A check that is not required was called a required check that did not pass; and a check whose own output says the machine ran out of memory was revised for.

## Decision

- **A timeout is re-run once, then a person decides.** With re-runs on (`HEPH_RERUNS` above zero; nothing changes while it is zero) a check is a timeout when the code host says `timed_out`, when it cancelled it and the job's annotations say it exceeded the maximum execution time, or when it reports it as `failure`, the job ran at least ten minutes, and one of the last five lines of its log is `##[error]The operation was canceled.`. The job's own limit is not readable from what the control plane can read, so the ten minutes is a floor chosen to keep a run cancelled early (by a person, or a runner that died) from being taken for one; a job whose limit is shorter than the floor is revised as a failure, which is the conservative reading. A timeout is re-run once however many re-runs are allowed, before any revision, and a real failure beside it is revised without it. A second timeout of the same check ends the ticket `heph:blocked`, with the reason, not `heph:failed`.
- **A base that is red for the same checks is not revised for them.** Before a revision, the newest runs of the checks on the base branch are read. When every failing check is red there too (`failure` or `timed_out`), the ticket ends `heph:blocked`, naming them, saying they fail on the base, and saying what a person decides. A base that cannot be read changes nothing.
- **A revision that pushed nothing is not followed by another.** When the head is still the commit the last check-failure revision started from, no further revision is made, and the comment says so. A person who approves the ticket again has asked for a fresh try.
- **What is handed to a person is brought up to date first.** A pull request that is behind its base, on a branch the runtime made, has the base merged in by the code host, with no agent run and no revision counted, before it is handed over when it is green, blocked, or failed only on checks the ruleset does not require. A failure of a required check is left alone: it is not handed over to be merged, and updating it would only start its checks again.
- **The comment says which failed checks are required.** A failure that includes checks the ruleset does not require names which are and which are not, and does not call a check that is not required one that must pass.
- **A failure the job's own output attributes to the environment is not revised.** The log is read for the kernel's `Out of memory: Killed process`, a sampler's `The machine rebooted during this run`, and the runner's notice that it was shut down or lost. When every failing check says so, the ticket ends `heph:blocked` with each explanation and the line that gave it, and a person confirms it. A failure beside one that does not is revised for the other only. The list is narrow on purpose: a test that mentions memory in its name is not a report.

## Consequences

- A flaky timeout costs one re-run and no agent spend; a job that is simply too slow costs one re-run and a person's decision.
- A job with a limit under ten minutes is never read as a timeout.
- Two more reasons end a ticket `heph:blocked` that ended `heph:failed` or in a revision, so the board shows them as questions.
- The lenses are not told of an environmental explanation: they run only on a green head, and an agent-side outcome that says a run was blocked by its environment is a later change.
