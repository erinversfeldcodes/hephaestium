# Database over its quota

The database refused for its account's or project's quota. `ControlPlane.Backpressure` notes
the refusal when work meets it (Postgres's `insufficient_resources`, SQLSTATE 53000, or the
words "exceeded the ... quota"), and the alert stays true for six hours after the last one. The
alert can be told only once the database answers again, because telling a person writes a row
to it; while it refuses everything, the outage is seen by the probe
([control plane down](control-plane-down.md)), whose line says "over its quota" when the health
route can tell.

## What it means

Neon's project is over a limit of its plan. On 2026-11-25 at about 05:37 UTC the production
project had transferred 5.58 GB since 2026-11-23 against a Free plan allowance of 5 GB a month,
and the control plane, the board and the executor link were all down. A plan upgrade was not
available then (a person decided), so the way out was to move fewer bytes.

## How to confirm

1. `curl -sS https://hephaestium-control-plane.fly.dev/api/health`: 503 with a reason that says
   the database refused for its quota.
2. The Neon console, project `hephaestium` (`damp-bar-96968173`): usage against the plan's
   limits for data transfer, compute hours and storage. *(unverified: the console's layout.)*
3. `fly logs -a hephaestium-control-plane` shows "the database is struggling; nothing new is
   taken on for N seconds" while it holds back.

## What to do

1. Find which limit: transfer, compute hours or storage. The one seen so far was transfer.
2. Transfer: what moves bytes is rows with large documents read whole. The fixes made after
   2026-11-25 read only the columns a pass uses; a new query that selects a whole `workloads`
   row (it carries the `record` and `workload` documents, about 78 KB together on average) is the
   first thing to suspect. `pg_stat_statements` on a copy of production, or query result sizes, shows which.
3. Compute hours: each open pull request has a preview with its own Neon branch, and an idle
   preview's compute is meant to suspend. List previews (`fly apps list`) and close the pull
   requests of those not needed; the daily sweep removes ones with no push for two days.
4. A limit that resets (the plan's period) frees the project by itself once the period turns
   *(unverified: when it turns, and whether every limit resets)*. Upgrading the plan is a
   person's decision.
5. Nothing needs restarting: the control plane resumes by itself when the database answers, and
   logs how long it struggled and what began it.

## How to know it is fixed

- `GET /api/health` is 200 and the next probe passes.
- The log says "the database struggled for N seconds ... and is well again".
- The alert itself stays true until six hours after the last refusal; that is the memory, not a
  live refusal. `GET /api/alerts` lists it until then.
- Usage in the console is falling or at a rate that fits the plan: check again the next day.
