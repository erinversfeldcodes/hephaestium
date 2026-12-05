# 0063. A ticket's life is one trace built from stored data, and a diagnosis is a rule that cites its spans

## Status

Accepted

## Context

A failure on a ticket crosses an implementer, reviewers, revisions, checks and the control plane, and the same input does not always behave the same. A person asking why a run started, or why two attempts of one ticket went differently, read each run's page and put the story together by hand. ADR 0062 made a workload a span; this makes the ticket the trace.

## Decision

### One trace for a ticket, built from what is stored

The trace id comes from the ticket (repository and number). `GET /api/tickets/:o/:n/trace` builds the tree on request from stored data and needs no exporter, so it is there for every ticket whether or not `HEPH_OTEL_ENDPOINT` is set. The tree:

- the **ticket** is the root;
- an **approval** span for each approval an implementation ran under (the login, at the time the approval says);
- a **run** span for each workload, with its steps and gates as children (ADR 0062), hung from what caused it;
- a **push** span for each commit a run's record names, at the time the run ended;
- a **pull request** span for each pull request a run's record names, as the control plane last saw it (state, checks, head commit), hung from the run that opened it; and a **settle** span for each announcement made on it (the state announced, for which head commit).

Span ids are derived from what the span is, so the tree and what is exported agree and a collector holds each once.

### What caused a run is its parent, and the run says what

| Run | Parent | `heph.cause.kind` |
| --- | --- | --- |
| first implementation, or one started again | its approval | `approved` |
| revision | the run it revises (`parent_id`) | the revision's recorded trigger: `gate_failed`, `review_blocked`, `checks_failed`, `base_moved`, or `unknown` for a run made before it was recorded |
| review | the run whose change it reads (`parent_id`) | `change_ready` |
| judging after a merge | the latest run that pushed to the merged pull request | `merged` |
| judging on the schedule or after a new approval | the ticket | `scheduled`, `reapproved` |
| questioning step | the run it follows, else the ticket | `questioning` |

The trigger, and its gate, lens, findings and checks, are the ones the control plane recorded when it made the run (`revision.trigger`, `completeness.trigger`). Nothing is added to what is recorded, and a trigger the record lacks is `unknown`, not guessed.

### What is not in the trace

The control plane keeps no record of these, so no span stands for them and the read says so in `not_recorded`: a webhook delivery's subject (only its id and the time received are kept); a settle pass that announced nothing; each check run and when it ended (only the pull request's latest state of its checks is kept); a push that left no commit in a run's record. A missing span is not an event that did not happen. No new table was made for this: a trace that needs them needs a decision to record them.

### A diagnosis is a table of rules and cites its spans

`ControlPlane.TraceDiagnosis` reads the tree and looks only at the **latest run** (by its start, then its id). The first rule that matches decides, and the answer is the category, one sentence made from the span's attributes, and the ids and names of the spans cited. It is not a model's reading, so the same tree gives the same answer and every cited span is in the tree.

| Rule | Category | Matches when the latest run | Cites |
| --- | --- | --- | --- |
| 1 | `human_input` | is `blocked` (it asked a person) or `cancelled` | the run |
| 2 | `timed_out` | is `timed_out` | the run |
| 3 | `gate_failed` | is `failed` and has a gate span whose outcome is not passed or skipped | those gates, the run |
| 4 | `base_moved` | is `failed` and was made because the base branch moved | the run |
| 5 | `runtime_failure` | is `failed` and no gate failed | the run |
| 6 | `review_blocked` | is a review whose verdict is `needs_revision` or `failed` | the run |
| 7 | the cause (`review_blocked`, `gate_failed`, `checks_failed`, `base_moved`) | has not ended and was made for that cause | the run, and the run it revises |
| 8 | `none` | has not ended, or completed, and none of the above | the run |
| none | `unknown` | is in a state no rule names, or the ticket has no run | the run, if any |

The list of categories is `human_input`, `timed_out`, `gate_failed`, `base_moved`, `runtime_failure`, `review_blocked`, `checks_failed`, `none` and `unknown`. An older failure that a later run mended is not blamed. A model's own diagnosis of a run (ADR 0044) is a separate finding about one run and is not an input here.

### Why two attempts differed

`GET /api/tickets/:o/:n/attempts/diff?a=&b=` reads the two runs' records and lists, field by field, what was recorded differently and what the same, for what each was given (the ticket's text as a hash, the earlier attempts it was told of, a person's answers, its trigger, the checks it was made to fix, the model asked, the configuration hash, the Athenaeum release and base commit, its limits) and what came of it (state and reason, gates, blocking findings, the model that answered, the commit pushed, skills loaded, cost). A field neither run recorded is the same. Nothing is inferred as to why a field changed.

### Where it is shown

A small "Why" panel on the ticket page: the diagnosis (category, sentence, the spans it cites), what started each run, and a comparison of two attempts the person picks. It reads behind the login, like every other read of a run.

## Consequences

- The trace is read from the stored rows of a ticket on every request, including each run's record; it is a read of one ticket and not of the fleet.
- A rule that is wrong is changed here and in `TraceDiagnosis`, which has one test for each rule, so a change shows which diagnoses it moves.
- The diagnosis reads the latest run only. A person who wants an older failure reads that run, or compares the two attempts.

## Open

The rule table is the author's reading of the states and causes recorded so far and has not been checked against a person's judgement of past failures; ADR 0056's calibration is how it would be.
