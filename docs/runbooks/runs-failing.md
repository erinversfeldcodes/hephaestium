# Runs failing past their objective

Of the runs that change a ticket (an implementation or a revision) and ended for a reason of the
work, fewer than the objective (default 80%) completed over the window (default 28 days): the
rest failed, timed out, or pushed a branch and opened no pull request. This is the "Runs
delivering" budget of ADR 0053 and the alert is true while it is burnt. A person is told of it
by the budget notice (one ticket in the repository `HEPH_SLO_NOTICE_REPOSITORY` names), not by
the notice of alerts, so one condition is one ticket.

## What it means

Workers are spending time and money on runs that do not deliver. From 2026-11-24 to 2026-11-26
most worker time went to such runs, and it was found by hand some days after it began.

## How to confirm

1. The Health page (`GET /api/slo`): the indicator, its sample, the budget used, and what to
   look at (the largest cause, the worst tickets, the longest gap).
2. The failed runs' own pages: the reason, the gate that stopped them and the diagnosis
   (ADR 0044) which names a cause and says whether it is in the system or in the ticket.
3. The causes recorded in `docs/postmortems/` so far, which are worth ruling out first: a loaded
   machine making tests time out, a disk with no room, runs stopping each other's processes, the
   database refusing. Check [workers absent](workers-absent.md), [disk](disk.md) and
   [database quota](database-quota.md) before reading individual runs.

## What to do

- A cause in the system: fix it as its own ticket, then re-approve the tickets it stopped.
  A diagnosis that repeats across three tickets in seven days is proposed as a ticket already.
- A cause in the ticket (too large, unclear, impossible): a person rewrites or splits it.
- Do not change the objective to make the alert go. `HEPH_SLO_OBJECTIVES` exists to tune a
  default that was chosen and not measured; that is a decision with a reason written down.

## How to know it is fixed

- The indicator's figure is back at or above the objective on the Health page. The window is 28
  days, so it recovers as newer runs deliver and failed ones age out: how long that takes depends
  on how many runs there are *(unverified: not measured)*.
- `GET /api/alerts` no longer lists `runs_failing`.
