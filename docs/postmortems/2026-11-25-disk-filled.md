# 2026-11-25: a worker's disk filled with the workspaces of runs that had not completed

## Summary

At 2026-11-25 20:03 UTC runs on a worker began failing with "No space left on device". 95 failed,
timed-out and blocked runs held 92.5 GB, about 1 GB each, mostly build output. The same gap had
filled a disk the day before: on 2026-11-24, 253 workspaces from gazebolang tickets #56 to #65 and 43
from hephaestium, 38 GB in all, were found in the old local runs directory and deleted by hand.

## Impact

- Runs failed with "No space left on device" (#371). How many, and which tickets, are **not
  recorded**.
- The worker's other work, and whether anything else on the machine was affected, are **not
  recorded**. ADR 0053 notes that from 2026-11-24 to 2026-11-26 most worker time went to runs that
  failed or timed out, and that this was found by hand some days after it began.

## Timeline

| Time (UTC) | What happened | Source |
| --- | --- | --- |
| 2026-11-24 | The old runs directory held 38 GB: 253 workspaces of gazebolang runs and 43 of hephaestium, none referenced. Deleted by hand. #371 is opened, 20:17. | #371 |
| 2026-11-25 20:03 | The disk fills: 95 failed, timed-out and blocked runs hold 92.5 GB; runs fail with "No space left on device". | #371 |
| date not recorded (the section is headed 2026-11-25 20:03 UTC) | #371 is amended with three items in order of importance: remove build output at once; refuse a claim under a floor; remove a run that left no record. On 2026-11-26 test databases are added by a person: 67 `heph*` databases on the machine's Postgres, 52 named `hephaestium_test<number>`. Tickets #453, #454, #455, #456 are opened at 10:13. | #371, #453, #454, #455, #456 |
| 2026-11-26 09:56 | Merged: a worker clears a finished run's workspace after a retention period (commit 3afd8f4, pull request #384). | git log |
| 2026-11-27 | The floor default is set at 5 GB from the 0.97 GB average of what was left behind (a measured average, not a run's peak, which is unmeasured). | #454 |
| 2026-11-27 18:19 | Merged: a worker refuses a new claim under the floor (commit d8299d1, pull request #485). | git log |
| 2026-11-27 20:12 | Merged: a run that ended without a record is removed once nothing holds it (commit 8e3df42, pull request #486). | git log |
| 2026-11-27 21:45 | While work on #456 was under way, a planted violation dropped every `heph*` database on the developer's own Postgres, including `hephaestium_dev` and `hephaestium_test`; #456 was given a safety section forbidding destructive proofs outside a throwaway server. | #456 |
| 2026-12-01 | The retention default changed to one hour (`--keep-runs-hours`); #565 gives each run a database of its own. | #371, git log |

## Cause

A run's workspace was never removed once its run ended, and a failed one was kept for 72 hours
(`HEPH_WORKSPACE_KEEP_HOURS`); each held about 1 GB of build output (#371). Nothing refused work
when the disk was nearly full, so runs started that could not finish (#454). The same gap had
produced the 38 GB of the day before.

## What detected it

Runs failing with "No space left on device". Who saw it and how soon after the first failure is
**not recorded**. No alert existed. The control plane does not see a worker's disk: a worker
under the floor claims nothing and says nothing, so the alert that would have fired is workers
absent (`docs/runbooks/workers-absent.md`), after 15 minutes of queued work.

## What went well, and what did not

- Went well: the ticket was written with the measured figures, and the fix was ordered by what
  mattered most (build output first), which is what the retention change and #453 did.
- Did not: the same cause had appeared the day before and been dealt with by hand; the cleanup
  was a person's action and nothing recorded it as an incident. A proof for #456 destroyed the
  developer's own databases.

## Actions

| Action | Ticket | State |
| --- | --- | --- |
| Clear a finished run's workspace after a retention period | #371 (commit 3afd8f4, pull request #384) | closed 2026-12-01 |
| Remove build output at once when a run ends without completing | #453 | closed 2026-11-27 |
| Refuse a new claim under a free-space floor | #454 (pull request #485) | closed 2026-11-27 |
| Remove a run that left no record once nothing holds it | #455 (pull request #486) | closed 2026-11-27 |
| Drop only a run's own test database, on a throwaway server in tests | #456 | closed |
| Alert, runbook and a postmortem so the next one is seen sooner | #466 | this change |
| A worker tells the control plane when it is refusing for disk | done in `heph worker`: it sends `POST /worker/disk` with whether it is refusing, the bytes free and the floor, once when it starts refusing and once when it claims again (`has_room` in `crates/heph/src/worker.rs`, unit-tested) | the control plane has no route for it yet, so nothing raises an alert from it: the disk alert still reads the control plane's own disk only, and a refusing worker still looks like an absent one until the route and the alert are built on the control plane's side |

## What this does not settle

- How much space a run needs at its peak: unmeasured (#454).
- Whether the floor and retention keep a worker from filling again over a fortnight, which is
  the done-when of #371; it has not been observed here.
