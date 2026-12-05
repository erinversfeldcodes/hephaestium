# 2026-11-25: the production database was cut off for its quota

## Summary

At about 05:37 UTC on 2026-11-25 the production database (Neon, Free plan) refused connections with
"Your account or project has exceeded the quota". The control plane, the board and the executor
link were all down. The project had transferred 5.58 GB since it was created on 2026-11-23, with
compute and storage well within limits. How long it was down and what restored it are **not
recorded**.

## Impact

- Everything that needs the database: the control plane, the board and the executor link were down
  (#397). Figures for how long, and for runs or tickets delayed, are **not recorded**.
- A permanent plan upgrade was not available, decided by a person, so the fix had to fit the Free
  plan's 5 GB a month (#397).

## Timeline

| Time (UTC) | What happened | Source |
| --- | --- | --- |
| 2026-11-23 | The production project is created. | #397 |
| 2026-11-25 about 05:37 | The database refuses connections: "Your account or project has exceeded the quota". Transferred since creation: 5.58 GB. | #397 |
| 2026-11-25 05:49 | #397 is opened, with a likely cause marked "not yet measured": whole `workloads` rows, which carry the `record` and `workload` documents, read on every settle pass and webhook. | #397 |
| 2026-11-25 05:50 | #398 is opened: five previews were awake, one with 45,884 seconds of compute in 13 hours, about 30 compute hours a day together. | #398 |
| 2026-11-25 06:28 | Measured on production: `for_change/2` reads 48 rows and about 4.6 MB for one delivery; all documents in the table together are 13 MB. | #397 |
| 2026-11-25 07:28 | The first run on #397 times out at 1800 s; the ticket's scope is narrowed to the webhook path. | #397 comments |
| 2026-11-25 07:48 | A second run opens pull request #403. | #397 comments |
| 2026-11-25 09:05 | Merged: webhook lookups filter by pull request and repository in SQL (commit 5e4fda4). | git log |
| 2026-11-25 15:00 | Merged: an idle preview lets its database suspend, and a quiet preview is removed (commit ad75d6b, pull request #409). | git log |
| 2026-11-26 08:22 | Merged: locking a workload for an event reads its id alone, not its documents (commit 496f183, pull request #429); at 12:11 the same for a second read (commit a391d65, pull request #441). | git log |
| 2026-11-25 06:26 to 2026-11-26 06:27 | Production's own `pg_stat_statements` over those 24 hours show the board's `runs_of/1` reading 7,627 rows (about 440 MB) and the pull request lookups 4,515 rows (about 140 MB). | #402 |
| 2026-11-26 19:20 | #402, reading only the columns each pass and the board use, is closed. | #402 |

## Cause

Measured: one webhook delivery read about 4.6 MB (48 rows of about 78 KB each), and a CI run
delivers a check-run event for each of its 14 jobs; there were 229 workflow runs from 2026-11-23
to 11-25 (#397). The board's and the pull request lookups read whole rows too (#402). Five awake
previews added compute hours on the same account (#398).

Concluded, not measured: that these reads together were what moved 5.58 GB. #397 itself says
the cause was "likely" and its bytes "not yet measured" when it was written; the figures above
were measured afterwards, and the share of the 5.58 GB each accounts for is **not recorded**.

## What detected it

The refusal itself: the database answered every connection with the quota message. Who saw it
first is **not recorded**. No alert existed; the alerts of ticket #466 (this set of runbooks) are
the response. The database-quota alert can be told only after the database answers again, since
telling a person writes a row to it, so a probe from outside is what sees the outage.

## What went well, and what did not

- Went well: the ticket was opened 12 minutes after the refusal and the byte measurement was taken within about fifty minutes of it, and the narrowed first
  fix was merged about three hours and thirty minutes after the refusal (#397, git log).
- Did not: the first run of the fix timed out; the control plane's health check said only that the
  database did not answer, not why (#397 asked for words; it now says it).

## Actions

| Action | Ticket | State |
| --- | --- | --- |
| Webhook path filters in SQL | #397 (pull request #403) | merged 2026-11-25; ticket closed 19:33 with the production measurement still owed |
| Board and pull request lookups read only the columns they use | #402 | closed 2026-11-26 |
| Locking for an event reads no documents | #428, #440 (pull requests #429, #441) | closed 2026-11-26 |
| An idle preview does not keep its database awake | #398 | closed 2026-11-25 |
| Say in words when the database refuses for quota | #397 (health), #466 | the health route says it as of #466 |
| Alert, runbook and an outside probe | #466 | this change |

## What this does not settle

- Whether production now stays inside 5 GB a month: the ticket's own goal is "only shown by a
  production measurement" (#397, judged "owed" 2026-11-25 08:19) and that measurement is **not
  recorded** here.
- Whether Neon's refusal carries SQLSTATE 53000 when it arrives as a query error; the alert reads
  both that and the message's words, and neither has been seen by the code.
