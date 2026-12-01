# 0046. Work is run in the order it is due, and a new ticket starts only within a limit on open ones

## Status

Accepted

## Context

Work was started faster than it was finished: the queue gave reviews first and then the oldest, and every approved ticket started as soon as a worker was free. On 2026-11-24 getting one review ahead of seven implementations took a hand-written update to the production database. A person decided on 2026-11-25 that new tickets start only within a limit on open ones, that nothing may starve, and that a person's reordering is respected. On 2026-12-01 a person decided that a block clears when the blocking ticket closes.

## Decision

### The order

Each waiting run is **due** at

```
due = queued_at + patience × (1 + consecutive_failures) / (1 + tickets_unblocked)
```

and runs are given earliest due first; ties by earlier `queued_at`, then lower ticket number.

| Kind of run | Patience |
| --- | --- |
| review | 1 minute |
| revision | 15 minutes |
| judging of a merged ticket, and a step of the questioning | 30 minutes |
| implementation | 4 hours |

- `consecutive_failures` is the number of the ticket's latest runs of a change in a row that failed or timed out.
- `tickets_unblocked` is the number of open tickets that name this one as blocking them.
- Waiting is what makes a run due, so none starves: whatever is queued later is due later than a run that has waited out its patience.
- A due time is recalculated when a blocking relation changes or a ticket merges or closes. For the same failures and blocks it never moves later.

### Pins and the reserved slot

- A person's move of a waiting run **pins** it, and those that must be pinned with it to hold the order asked for. Pinned runs are given first, in the person's order, and recalculation never writes to them. A pin belongs to that queued run; the next run of the ticket is not pinned.
- While at least one pull request is open and the fleet has two slots or more, one slot is **reviewing**: it is given only reviews and revisions, never a new implementation. A slot becomes it as soon as one is free, never by interrupting a run; a slot already running such work counts as it; it may stand idle; and a waiting claim is woken when such work appears. With no pull request open, or one slot, nothing is reserved. A worker that does not say how many slots it has is one slot.

### One run of a ticket at a time

A ticket has at most one queued or running implementation or revision. A newer request replaces the queued one. Reviews under different lenses are not affected.

### The limit on open tickets

- A ticket that has **never started** begins only while the open tickets number fewer than `ceil(1.5 × connected slots)`. The multiplier is configurable.
- **Open** is *in flight* plus *needs you*, each counting tickets, not runs:
  - **In flight**: a ticket that has started, is not closed, and has work queued or running, or a pull request waiting on its checks or reviews.
  - **Needs you**: a ticket that has started, is not closed, and waits on a person: a question, a failure or a cancellation with nothing queued, or a merged pull request whose verdict is owed or could not be judged.
- A ticket leaves the count when it closes. A person drops a ticket they will not finish by closing it as not planned.
- Reviews, revisions, retries and judging of open tickets carry on at the limit.
- Two kinds of never-started ticket may start over it: one that an open ticket is stuck without (it blocks an open ticket), and one a person has moved earlier. A run pinned only to hold its place, or moved later, may not. So the limit cannot deadlock: when every open ticket waits on one not started, that one may start.
- The limit is applied when a run is claimed, which is when the connected slots are known. A ticket held back stays queued and says why.

### A failure that repeats

When a revision ends and meets the same error it was started for, no further revision is queued: the ticket is held and a person is told. The same error is the same check failing with the same output, numbers, times and colour codes aside, or the same lens raising the same finding. A person's re-approval releases it. (Decided 2026-12-01.)

### What is recorded

For each run, when it was queued and when it was given, and for each worker slot the time it was connected with nothing given to it, so that patience values and the multiplier can be tuned from them.

## Worked example

Production, 2026-11-25 07:53:54 UTC: thirteen runs were waiting. Assuming no failures and no blocks:

| Run | Queued | Due | Given |
| --- | --- | --- | --- |
| two reviews of ticket 391 | 07:52:07 | 07:53:07 | first |
| three reviews of ticket 385 | 07:53:10 | 07:54:10 | next |
| three reviews of ticket 397 | 07:53:54 | 07:54:54 | next |
| revision of ticket 338 | 07:46:39 | 08:01:39 | **replaced** by the newer one queued ten seconds later |
| revision of ticket 391 | 07:46:42 | 08:01:42 | after the reviews |
| revision of ticket 338 | 07:46:49 | 08:01:49 | after 391's |
| questioning step of ticket 361 | 07:47:36 | 08:17:36 | after the revisions |
| implementation of ticket 373 | 07:47:53 | 11:47:53 | last |

The order is close to what happened that morning. The difference is later: a revision queued at 11:35 would be due at 11:50, so the implementation of 373, waiting since 07:47, would be given before it. Before this decision it would have waited behind every revision and review that arrived.

## Tests the build tickets owe

**One run at a time and the limit**

- At the limit nothing new starts, and a revision still does.
- Closing an in-flight ticket frees nothing while the total is still at the limit.
- A ticket that blocks an open one starts over the limit, and so does a pinned one.
- Two requests for one ticket leave one queued.
- A merged ticket whose verdict waits on a person counts and is listed under *needs you*.
- A held ticket says why.

**The order**

- An old implementation is given before newer revisions once it is due.
- A pinned run stays pinned through a recalculation.
- A ticket that unblocks seven is due eight times sooner.
- Recalculation never moves a due time later.
- The same error twice holds the ticket and tells a person; another error from the same check is revised.
- The waiting time of each run and the idle time of each slot are recorded.

**The reserved slot**: one slot; several slots; the reviewing slot's worker lost; the last pull request closing.

## Consequences

- The queue's order is no longer readable from creation times; the API and the Queue page show each run's due time and why it cannot run.
- A review is due within a minute of being queued, so under a steady stream of reviews other work waits until its own due time passes theirs, and no longer.
- The patience values and the multiplier are chosen and not measured; the records above are how they are to be measured.

## Open

Nothing is left open from the epic's list. The patience for judging and questioning steps, and "drops it" meaning that the ticket is closed, were not in the decisions of 2026-11-25 and are this record's own.
