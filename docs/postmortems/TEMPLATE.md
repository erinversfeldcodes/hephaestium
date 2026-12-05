# YYYY-MM-DD: what happened, in a few words

Copy this file to `docs/postmortems/YYYY-MM-DD-<what-happened>.md` (the date the incident
began) and fill it in within a week of the incident. A postmortem is about the system and not
about a person: it says what let this happen and what is changed so that it cannot, not who
did it.

Write only what a source shows, and name the source: a ticket, a commit, a log line, an ADR, a
run. Where the sources do not say (an exact time, who noticed, how long it lasted), write **not
recorded**. A guess written as a fact is worse than a gap.

## Summary

Two or three sentences: what stopped, for how long, and what it cost.

## Impact

What was lost or delayed, in figures a source gives (runs failed, tickets delayed, dollars,
gigabytes). Say what was not measured.

## Timeline

Times in UTC. One line each, each with its source.

| Time | What happened | Source |
| --- | --- | --- |

## Cause

What made it happen, as the evidence shows it, one level below the first thing seen. Separate
what was measured from what was concluded, and say which each is.

## What detected it

How it came to be known: an alert (which, from `docs/runbooks/`), a person, a failing run. Say how
long after it began. If nothing detected it and a person happened to look, say that, and say which
alert would have.

## What went well, and what did not

Short lists. What limited the damage, and what made it larger or longer.

## Actions

Each action is a ticket, so that it is worked, not remembered. An action with no ticket is not
yet an action.

| Action | Ticket | State |
| --- | --- | --- |

## What this does not settle

Open questions, and what would answer each.
