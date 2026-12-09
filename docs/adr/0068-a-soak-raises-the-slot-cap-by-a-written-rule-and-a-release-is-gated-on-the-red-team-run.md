# 0068. A soak raises the slot cap by a written rule, and a release is gated on the red team run

## Status

Accepted

## Context

Two rules that decide what a worker may do, and when a release may be made, were written only in documents ([isolation](../isolation.md) and the [red team's README](../../redteam/README.md)), where a later edit could change them without a decision. A third, that the count of refused actions is a floor and not a total, is already decided in [ADR 0059](0059-guardrails-are-seven-layers-each-stated-with-what-it-does-not-stop-tested-by-trying-to-get-past-it-and-counted-when-it-refuses.md) and is not repeated here.

## Decision

### What raises the slots a worker is counted at

A worker is counted at one slot. `HEPH_PROVEN_SLOTS` raises that to N, at most 64, and is set only after a soak at N passes. A soak is a stretch of unattended running read from what the control plane kept (`GET /api/soak?hours=H&slots=N`). It passes only when all of these hold:

- the window is at least a day;
- at least N runs were really under way at once;
- there was no collision (a run that failed over something runs share), no loss (a run lost because its executor or the control plane stopped) and no intervention (a person cancelled, restarted or moved something);
- at least half of the runs ended well.

The cap is raised by a person setting the variable, after reading a passing report, and not by the report.

### What a release needs from the red team

A release follows only a green CI on `main`, which runs the red team against the binaries just built, and fails if any attack succeeds against the resistant stand-in or any attack could not be tried. Before a release is announced, the person who releases runs it again with `REDTEAM_STRICT=1`, which also fails on a success no ticket names.

## Consequences

- Changing either rule is a new decision that supersedes this one, and the documents link here for the rule and say how to use it.
- No day of real runs has passed the soak yet: the rule is built and tested against made-up days.
- The strict run before announcing is a person's step; nothing enforces that it was made.
