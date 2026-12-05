# 2026-11-26: runs killing each other

This one is three events of two days with one shape: a process that belongs to one run stopped,
or slowed, another's. It is written as one incident because the actions overlap.

## Summary

- 2026-11-25: 219 orphaned `while :; do :; done` loops were found, running 4 hours 22 minutes; load
  average on the 14-core machine was 274 and eight tickets' runs timed out (#385).
- 2026-11-25 about 12:10: two workers on one machine each took the other's live run for a finished
  one and stopped its processes; both runs ended "the agent exited with code 137" (#413).
- 2026-11-26 07:23:55: an agent ran `pkill -f "mix test"` and stopped two other runs' agents, which
  ended "the agent exited with code 143" one second apart (#434).

## Impact

- Eight tickets' runs timed out under load: #331, #346, #347, #361, #367, #371, #373 and #377
  (#385). Their cost in dollars and worker time is **not recorded**.
- Two runs ended with code 137 on 2026-11-25 (#373's, and athenaeum#63's) (#413), and two with code
  143 on 2026-11-26 (#387's and #424's) (#434).

## Timeline

| Time (UTC) | What happened | Source |
| --- | --- | --- |
| 2026-11-22 | #277 asks for a proof that a test fails under CPU load. | #277, #386 |
| 2026-11-25 before 03:41 | #277's agent starts endless shell loops to simulate load, and they outlive its run: 219 found with parent pid 1, 4 hours 22 minutes running. (#386 says its first attempt started 168; the two figures are not reconciled in the sources.) | #385, #386 |
| 2026-11-25 03:41 and 03:45 | #385 and #386 are opened. | #385, #386 |
| 2026-11-25 09:30 | Merged: stop everything a run started when it ends, and tell the agent not to load the machine (commit 77a6ab8, pull request #389). | git log |
| 2026-11-25 about 12:10 | `laptop` stops process 939 in #373's run, which `laptop-2` is running; `laptop-2` stops process 1925 in athenaeum#63's run, which `laptop` is running. Both ended with code 137. | #413 |
| 2026-11-25 12:11 | #413 is opened. | #413 |
| 2026-11-26 07:23:55 | #402's agent runs `pkill -f "mix test"`. The agent was started with its prompt as a command-line argument and, since #425, the prompt names `mix test`, so the pattern matched other runs' agents. #387 and #424 end with code 143. | #434 |
| 2026-11-26 07:25 | #434 is opened. | #434 |
| 2026-11-26 09:20 | Merged: the prompt goes on standard input and `pkill` is refused (commit a9871df, pull request #435). | git log |
| 2026-11-26 22:45 | Merged: a worker's leftover sweep stops processes only under run directories nobody holds (commit d9635f4, pull request #414). | git log |
| 2026-12-04 | #386 (fixed bounds on artificial load) is closed. | #386 |

## Cause

- Load: the agent had no limit on what load it could make and no one stopped the processes when
  its run ended (#385, #386). Concluded from the ticket: the timeouts were from the load, since
  the load average was 274 on 14 cores when the eight runs ran past their 1800 s timeout.
- Sweep: the sweep added by #389 took every run directory it did not know to be live for a
  finished run, so with two workers on one machine each stopped the other's (#413).
- Pattern kill: a pattern in a prompt matched on other runs' command lines (#434).

## What detected it

For the load, the orphaned processes were found on the machine (#385); by whom and by what
means is **not recorded**. The sweep and the `pkill` were found from the runs that ended with
code 137 and 143, #413 within about two minutes of the stops and #434 within two minutes
of the `pkill` by the time stamps; who is **not recorded**. No alert existed. An
elevated failing share would have burnt the delivery budget (ADR 0053), which says it was
found by hand some days after it began.

## What went well, and what did not

- Went well: each had a ticket within minutes, with times and process ids that made it
  reproducible.
- Did not: each fix created the next: the sweep that stopped leftover processes (#389) stopped
  another worker's live ones (#413), and a prompt naming `mix test` (#425) made a pattern kill
  reach other runs (#434). The first two days of runs were not isolated from each other.

## Actions

| Action | Ticket | State |
| --- | --- | --- |
| Stop a run's whole process tree when it ends; tell the agent not to make load | #385 (commit 77a6ab8, pull request #389) | closed 2026-11-25 |
| Fixed bounds on artificial load, enforced by the executor | #386 | closed 2026-12-04 |
| A worker's sweep spares other workers' runs | #413 (commit d9635f4, pull request #414) | closed |
| The prompt is not on the command line and an agent stops only its own processes | #434 (commit a9871df, pull request #435) | closed |
| A failed prompt write fails the run with its reason | #437 | closed |
| Parallel and unattended runs are isolated and shown to be safe | #471 | open |
| Detect it sooner: the delivery alert and a runbook | #466 | this change |

## What this does not settle

- Whether runs are now isolated enough for parallel work: #471 is open and its soak is how that is
  shown.
- Why the two counts of loops (219 found, 168 started by the first attempt) differ.
