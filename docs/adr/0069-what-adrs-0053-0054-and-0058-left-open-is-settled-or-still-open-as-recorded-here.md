# 0069. Each question ADRs 0053, 0054 and 0058 left open is settled by the code, or stays open with its reason

## Status

Accepted

## Context

[ADR 0053](0053-service-levels-are-five-indicators-read-from-stored-records-each-with-an-objective-and-a-budget.md) and [ADR 0054](0054-the-fleet-is-modelled-as-a-queue-read-from-recorded-runs-and-checked-against-what-happened.md) end in an Open section, and [ADR 0058](0058-context-is-given-up-front-only-for-what-the-run-cannot-find-and-its-size-compactions-and-cache-use-are-recorded.md) ends its Decision with "What this does not decide". An accepted record is not rewritten, so what became of each question is written here, once, and each of the three records carries only a status line pointing to this one. Read against the code and the documents on 2026-12-08.

## Decision

### ADR 0053, service levels

| Question | State | Where |
| --- | --- | --- |
| The first window of marks says nothing of availability | **Settled.** Availability is not judged until the control plane has been watched for a day in the window: with fewer hours it reports its sample as unknown and says how many hours it has, and with no mark at all it says none has been recorded. | `control-plane/lib/control_plane/slo.ex` (`@watched_for`, `availability/3`) |
| The default objectives are the author's and not a person's | **Still open.** The defaults are unchanged (`HEPH_SLO_OBJECTIVES` in `deploy/settings.txt`, `@defaults` in `slo.ex`) and any one is replaced by the setting. They are chosen, not measured, and a person has not confirmed them. | `deploy/settings.txt` |
| Availability and spend defaults to be revisited once a month of data exists | **Still open.** The marks table was created on 2026-12-05, so on the day of this record there are three days of marks and no month. The revisit is due from about 2027-01-05, against what `GET /api/slo?days=28` then shows. | `control-plane/priv/repo/migrations/20261205100001_create_slo_records.exs` |

### ADR 0054, the fleet model

| Question | State | Where |
| --- | --- | --- |
| Two horizons are a small check; a longer back-test over rolling moments when a month of history is held | **Still open.** The back-test is as the record says: two cuts, one and two horizons back, with a horizon of seven days and a window of fourteen. A month of history is not held yet, for the same reason as above. | `control-plane/lib/control_plane/fleet_model.ex` (`@horizon_days`, `@window_days`, `backtest/2`) |
| The slots in the back-test should be read from a history of connected slots once one is kept | **Still open.** No history of connected slots is kept; the model uses the most runs seen at once after the moment, and its documentation says so. Keeping one is a table and a job and is not decided here. | `fleet_model.ex` (`backtest/2` documentation) |

### ADR 0058, context

The record has no Open section; its closing section lists what it does not decide.

| Question | State | Where |
| --- | --- | --- |
| Which policy is best | **Still open**, by design: the record sets down the policy in force and the means to compare another. No two-arm comparison of a context policy has been made. The run record carries `context_use`, and the replay tests read it, but nothing here has been run on the corpus as a pair. | `crates/heph/tests/eval_replay.rs` |
| A ceiling on context size, and an action at it | **Still open.** Too few runs are measured for a threshold to be better than a guess. | none |
| A memory the agent writes for its successor | **Settled as rejected** in ADR 0058 itself, to be revisited only with a measure. Nothing has been built. | ADR 0058, "What persists between attempts" |
| The runtime's compaction thresholds | **Still open.** They are the runtime's own, left at their defaults. Whether the runtime reports a compaction as ADR 0058 assumes is also still unverified against a live run: the one fixture with a compaction line is written by hand. | `crates/executor/tests/fixtures/claude-code/long-run.jsonl` |
| How a person reads the figures beyond showing them on the run's page | **Settled for the run's page.** The run page has a Context section with the peak, the requests, the compactions and the cache-read share, and says so when a run has none recorded. Nothing beyond that page, such as a trend across runs, exists. | `dashboard/src/views/RunPage.tsx` |

The description that ADR 0058 held under "What the code does today" is not a decision and is now [docs/context-use.md](../context-use.md), where it can be corrected as the code changes. The ADR keeps a link.

## Consequences

- A question that is still open stays open in this record, with the date it can next be looked at where there is one; a person who settles one writes a new record that names this one, and does not edit this.
- The three earlier records are changed by a status line only (and, for 0058, the moved section's link).
- The monthly revisit of the service-level defaults and the fleet back-test is due in early January 2027.
