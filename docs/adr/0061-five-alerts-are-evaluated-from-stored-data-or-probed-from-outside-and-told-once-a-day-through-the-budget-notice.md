# 0061. Five alerts are evaluated from stored data or probed from outside, and told once a day through the budget notice

## Status

Accepted

## Context

Three incidents on 2026-11-25 and 2026-11-26 were each found by a person and not by the system: the database was cut off for its quota, a worker's disk filled with the workspaces of runs that had not completed, and runs stopped each other's processes (see `docs/postmortems/`). ADR 0053 gave a burnt budget a route to a person, a ticket in one repository; it measures how work goes over weeks, not whether the machinery is there now.

## Decision

Five alerts, each a condition that is true or not at a moment, each with a runbook in `docs/runbooks/` and a name in `ControlPlane.Alerts`.

| Alert | True when | Seen how | Why this and not another |
| --- | --- | --- | --- |
| `control_plane_down` | the control plane does not answer, or says its database does not | `scripts/check-control-plane.sh` against the public `GET /api/health`, run every 15 minutes by `.github/workflows/probe.yml` | It cannot be seen from inside. The workflow opens one ticket if none is open, and the same ticket is not opened twice. |
| `database_quota` | the database refused for its quota in the last six hours | `ControlPlane.Backpressure` notes Postgres's `insufficient_resources` (SQLSTATE 53000) or the words "exceeded the ... quota" when work meets it | The only record of a refusal is in memory: while the database refuses everything nothing can be written. It is remembered across the success that follows and told once the database answers. The outage itself is the probe's. |
| `disk` | free space where the control plane's runs are kept is below `HEPH_MIN_FREE_MB` | `ControlPlane.Disk`, the check a run already makes before it starts | It is what the control plane can read of itself. |
| `workers_absent` | a queued, unleased workload has waited more than 15 minutes and no executor of its approver has been there lately | stored workloads and `DeviceTokens.connected?` | A worker refusing claims for its own disk says nothing, so this is also how a worker's full disk shows. |
| `runs_failing` | the delivery budget of ADR 0053 is burnt | `Slo.report` | One indicator, one definition. |

A person is told by the route of ADR 0053: a ticket through the Tracker boundary in `HEPH_SLO_NOTICE_REPOSITORY`, off unless it is set, never labelled for a run. The claim is a row of the same table (`slo_notices`), keyed `alert:<key>`, so there is one record and one way to raise a notice (`Slo.Notice.tell/5`); a budget's claim is its indicator's key. Each newly true alert is claimed before the ticket is made and given back if the ticket cannot be made; alerts newly true in one pass share one ticket.

- **A period is a day.** A burnt budget is told once a window because it describes weeks; an alert describes now, and a condition still true a day later is a person not having acted, so it is told again. A condition that flaps inside a day is told once. The job runs every 15 minutes.
- **`runs_failing` is not told here.** The budget notice already tells the delivery budget, so telling it again would make two tickets for one condition. It is listed as an alert, with its runbook, so that the Health page shows it.
- **`control_plane_down` is never evaluated here.** `GET /api/alerts` lists what is true now, behind the login, and the Health page shows each with its runbook.
- **`GET /api/health` is public.** It is the first public route beyond the login's three, because a probe from outside has no session. It answers `{"status":"ok"}` or 503 and a reason, and nothing else, as the private listener's `/health` does. Before this the only public check, `/`, needed no database and so could not see the incident of 2026-11-25.

## What is not seen

- A worker's own disk, memory or crash. A worker says nothing to the control plane when it refuses claims, so only the absence is seen. A worker that reports why it is refusing would be a change to the claim protocol and is not made here.
- A database that refuses while the control plane has not met it: a quota refusal is remembered only in the memory of the running process, so a restart loses it.
- The 15-minute wait and six-hour memory are chosen and not measured.
- The probe asks only once the repository's schedule fires; GitHub may delay or skip scheduled runs, and stops them in a repository with no activity for 60 days *(from GitHub's documentation as remembered, not observed)*.

## Consequences

- No migration: the table exists.
- A job, `RaiseAlerts`, every 15 minutes, and two reads: `GET /api/alerts` and `GET /api/health`.
- A person who sets `HEPH_SLO_NOTICE_REPOSITORY` receives alert tickets as well as budget tickets.
