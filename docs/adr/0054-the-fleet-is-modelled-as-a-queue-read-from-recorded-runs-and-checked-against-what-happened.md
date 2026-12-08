# 0054. The fleet is modelled as a queue read from recorded runs, and checked against what happened

## Status

Accepted. Its Open section is carried, one question at a time, by [ADR 0069](0069-what-adrs-0053-0054-and-0058-left-open-is-settled-or-still-open-as-recorded-here.md).

## Context

How many slots to run, in parallel, under what limit on open tickets, was chosen by feel. On 2026-11-26 six runs in parallel finished less than one at a time had (#470), because each took longer beside the others, and it was found by hand. A person needs to ask "what would three slots do" and be told what it would finish, what it would cost and how long a run would wait, and needs to know how far to trust the answer.

## Decision

`ControlPlane.FleetModel` answers `GET /api/fleet?slots=N`, and the dashboard's Fleet page shows it. It is a queue with N servers, small enough to be read and argued with, and it uses nothing that was not recorded.

### Inputs, from the last 14 days of records

- **Arrivals**: workloads queued in the window, a day; the arrival rate of work.
- **Run time**: the start to the end of each run that has ended. The model takes the mean, the variance (as the squared coefficient of variation) and the time a run takes alone.
- **Sharing**: for each run, the mean number of runs under way while it ran, itself counted. A least-squares line of duration on that number gives how much longer a run takes for each other run beside it, as a share of its time alone. It is used only where the records show runs at more than one level of sharing (a spread of at least half a run in the mean number at once); otherwise the model says the cost of sharing is not in the records, assumes none, and flags any prediction for more slots than were ever seen sharing as extrapolated.
- **Failures**: the share of runs that failed or timed out, and the share of worker time that went on them.
- **Spend**: the mean dollars the ledger holds for a run (nil where no run reported dollars at all).
- **Tickets**: the tickets whose pull request merged in the window, how long each was open from its first run to the merge, and so the runs a ticket takes. With fewer than three merged these are nil.

### The model

For N slots and a limit of `ceil(multiplier × N)` open tickets:

1. A run takes `base × (1 + k × (busy − 1))`, where `busy` is the slots in use and `k` the measured cost of sharing. How many are in use depends on how long runs take, so it is found by iterating to where they agree.
2. The most runs a day the slots can finish is `N × 86400 / (that time at N busy)`.
3. The limit on open tickets lets through at most `limit / days a ticket stays open` tickets a day (Little's law), which is that times the runs a ticket takes in runs.
4. What is finished is the least of what arrives, the slots' capacity and the limit's.
5. Where what is let through is less than the capacity, the wait for a slot is the Erlang C wait of an M/M/N queue, scaled by `(1 + cv²) / 2` for how uneven run times are (Allen and Cunneen). Where it is not, the queue grows by the difference each day, and the model says so and gives no wait.
6. Cost a day is runs finished × dollars a run; a ticket costs what its runs cost.

It assumes runs arrive independently at the recorded rate and that approval and the limit do not change what arrives. Both are false in part, and the back-test shows how much.

### Where it binds

Three ceilings, in runs a day: the slots, the open-ticket limit and what arrives. The least is what binds now; the second least is what binds after that is relaxed. The failure rate and the budget are not ceilings but are shown with their figure: what a share of worker time lost to failures costs in runs a day, and whether a ticket costs more than the objective of ADR 0053, in which case the budget binds before the slots do. A ceiling the records cannot support (the limit, with too few tickets merged) is shown as not known and does not take part.

### Too little data

With fewer than 20 runs ended in the window the model predicts nothing and says how many it had. A figure with no records behind it (cost with no dollars reported, tickets with fewer than three merged) is not shown as a number. These are refusals, not defaults: a guess with a plausible shape is worse than none.

### The back-test

At each of two earlier moments, one and two horizons (7 days) before now, the model is fitted to only the 14 days before that moment, predicts for the slots that were then in use, and is set beside what happened in the 7 days after: runs finished a day, dollars spent a day, tickets merged a day, and the mean wait of runs given in them. The slots are the most runs seen at once in the week after, because the control plane keeps no history of how many were connected; that under-states a fleet that was never full, and does not change a prediction made where the queue was empty. Each figure carries the predicted value, the actual value and the error as a share of what happened; a figure with nothing that happened, or no prediction, has no error and says why, and the mean of the absolute errors is shown. A moment with too few records before it is shown as not predicted.

## Why this and not something larger

- A simulation or a fitted regression would fit the recorded runs closely and explain nothing; a queue with five named inputs can be read, and each input can be checked against its source.
- A measured cost of sharing is the one thing the incident of 2026-11-26 depended on, so it is the one thing the model fits beyond averages, and it says when it cannot.
- A machine's CPU, memory and disk load are not recorded, so they are not inputs; the cost of sharing is what they come to, measured at the level of the run.

## Consequences

- No new table: the model reads workloads, the spend ledger, pull requests and the idle time of slots.
- The Fleet page shows a prediction for any number of slots from 1 to 64, the measured error of the model, and what binds.
- The error shown is of this model on this history. A week that was unlike the weeks before it is badly predicted, and the back-test says so once it has happened.

## Open

Two horizons are a small check. When a month of history is held, a longer back-test over rolling moments would say more. The slots in the back-test should be read from a history of connected slots once one is kept.
