# 0053. Service levels are five indicators read from stored records, each with an objective and a budget

## Status

Accepted. Its Open section is carried, one question at a time, by [ADR 0069](0069-what-adrs-0053-0054-and-0058-left-open-is-settled-or-still-open-as-recorded-here.md).

## Context

Nothing stated what working means. From 2026-11-24 to 2026-11-26 most worker time went to runs that failed or timed out, and it was found by hand, some days after it began. A run that fails costs a worker slot, money and a person's attention; a control plane that is down costs all work; a ticket that waits days for a merge is work that is not delivered. A person needs to be told when any of these has gone wrong enough to act on, and needs to know what to look at, without watching a dashboard.

## Decision

Five **indicators** are read from what the control plane already keeps: workloads and their states and times, the pull request each reached, the spend ledger, and a mark written every five minutes while the control plane runs. Each has an **objective**, and an objective leaves a **budget**: the amount of the bad thing it allows over a window. A budget is **burnt** once the bad thing has used more than it allows.

| Indicator | Good and bad | Default objective |
| --- | --- | --- |
| Runs delivering | Of the runs that make a change (an implementation or a revision) and ended for a reason of the work, those that completed over those that failed, timed out or pushed a branch and opened no pull request | at least 80% |
| Approval to merge | Of tickets whose first run was queued in the window, those merged within 24 hours of it; one unmerged past 24 hours is missed; one closed unmerged, or not yet 24 hours old, is left out | at least 80% merge within 24 hours |
| Worker time wasted | Of the time workers spent on runs (start to end), the time of runs that failed, timed out, were lost, collided over what runs share, were cancelled, or were stopped by the usage limit, by cause | no more than 35% |
| Control plane availability | Of the five-minute marks from the first in the window to its end, those present | at least 99% |
| Spend for each ticket delivered | Dollars in the ledger in the window, over all tickets and all kinds of run, over the tickets whose pull request merged in the window | no more than $10 |

The window is 28 days by default and the dashboard may ask for another (1 to 90). Every objective and the window are the setting `HEPH_SLO_OBJECTIVES`, as `key=value` pairs naming `window_days`, `delivery`, `merge`, `merge_hours`, `waste`, `availability` and `spend_usd`; each replaces its default one by one, and a key that is unknown or a value out of range stops the control plane starting. The defaults are chosen, not measured: they were set from what the incident showed (most worker time went to runs that failed or timed out, as #461 says it was found by hand and not measured, which this would have burnt more than once over) and are expected to be tuned from what the dashboard then shows.

### What is said and what is not

- An indicator with fewer than five events behind it is **unknown**, and says how many there were. It shows no figure. The same is true where it cannot be measured: availability is unknown until a day of marks has been seen, and spend is unknown until five tickets have merged.
- Each indicator states what it **cannot know**. Availability is seen from inside: a control plane that ran but could not be reached from outside leaves its marks and counts as available, and the marks begin when the job that writes them first ran, so what came before is unknown and is not counted as either. Merge and spend do not see a ticket delivered through an epic's integration branch, because the pull request that merges is the epic's and is not tied to the tickets under it. Spend counts dollars only, since a unit is never converted.
- A reading is a pure function of the records and the window: the same records give the same report.

### The notice

A person is told once for each burnt budget and window. A **period** is a fixed stretch of the window's length counted from 1970, so the answer to "was this told in this window" does not move with the clock. Where `HEPH_SLO_NOTICE_REPOSITORY` names a repository (one, `owner/name`; the deploy script checks that it is within `HEPH_REPOSITORIES`, and the control plane does not at start), an hourly job reads the window ending now and, for each burnt budget not yet claimed for the period, claims it by inserting a row, then makes one ticket in that repository covering every budget it newly claimed. A claim is made before the ticket so that two jobs at once make one ticket, and is given back if the ticket could not be made, so the next run tries again. The ticket names each budget, the objective, the figure, the sample, the budget used and what to look at: the largest cause, the worst few tickets in that repository (other repositories' tickets are counted, not named), the longest gap. It never quotes what an agent or a run said; that is read behind the login. A budget still burnt a whole window later is told again, since a person has then had a window to act. Nothing is raised, and nothing is read for the purpose, where no repository is named: the notice is off by default and never switched on by the control plane.

The ticket is a notice, not an approval: it is not labelled for a run.

## Why these and not others

- **Delivering, wasted and merge** are the three things that cost most on 2026-11-24 to 11-26, and each is a ratio of events that were recorded already. Delivering says whether work works; wasted says what it costs when it does not; merge says whether what works arrives in time to matter.
- **Availability** is included because every other indicator is silent while the control plane is down.
- **Spend per delivered ticket** ties the cost to what was got for it. Spend alone falls when nothing runs, which is not good.
- **Not run duration or queue wait.** They depend on how many slots are connected and how much work was given, both of which a person chooses, so a breach would not mean something is wrong. The fleet model (ADR 0054) reads them to predict, not to judge.
- **Not review precision, finding counts or test counts.** They measure the quality of what runs produce, which is a person's judgement of what was merged, and the verdict of a lens is already shown where it is read. A budget on them would reward gaming the count.
- **Not response time or error rate of the API.** The API has a handful of users; availability of the control plane is what matters to them, and the marks give it.
- **Fewer than five**, not more: this is a system with a handful of runs a day, and a larger minimum would leave every indicator unknown for most of a window.

## Consequences

- A table `liveness_beats` takes one row for each five minutes, kept 120 days, and `slo_notices` takes one row for each budget and period.
- `GET /api/slo?days=N` answers the report, and the dashboard's Health page shows each indicator with its objective, budget remaining, window and sample size.
- A burnt budget reaches a person as a ticket in one chosen repository. Choosing none is a choice that nothing is told.

## Open

The default objectives are the author's and not a person's. The first window of marks says nothing of availability; the defaults for availability and spend should be revisited once a month of data exists.
