# Control plane down

The control plane does not answer, or answers that its database does not. It cannot detect
this itself, so it is probed from outside: `.github/workflows/probe.yml` runs
`scripts/check-control-plane.sh` every fifteen minutes and opens a ticket titled "The control
plane does not answer" if it fails and none is open. The setting that names the address is the
repository variable `HEPH_PROBE_URL`; without it the probe asks
`https://hephaestium-control-plane.fly.dev`. A probe cannot start itself: GitHub stops scheduled
workflows in a repository with no activity for 60 days *(unverified: from GitHub's documentation as
remembered, not observed here)*, so a quiet repository needs the workflow enabled again.

## What it means

All work stops. Executors cannot claim, webhooks are refused or lost until redelivered, the
dashboard does not load or cannot read. The line the probe printed says which of three it is:

- "could not be reached": the machine, Fly's proxy or DNS does not answer.
- "is up and says its database is not": the control plane runs and the database does not answer;
  the reason is in the line. If it says "over its quota", this is [database quota](database-quota.md).
- "answered N to its health route": something other than the control plane answered, or a
  release changed the route.

## How to confirm

1. Run the probe yourself: `scripts/check-control-plane.sh https://hephaestium-control-plane.fly.dev`.
   It exits non-zero and says why.
2. `fly status -a hephaestium-control-plane` shows whether the machine is running and passing its
   two checks (`fly.toml` defines them: the dashboard's `/` and the database check on port 8080).
3. `fly logs -a hephaestium-control-plane` shows why it stopped or is not healthy.
4. `fly releases -a hephaestium-control-plane` shows whether a deploy came just before.

## What to do

- A deploy came just before: roll back as in
  [the hosted runbook](../runbook-hosted-control-plane.md#roll-back). The release command
  migrates first, and if it failed the old version keeps serving, so a down control plane after a
  deploy is the new image failing its checks.
- The database does not answer: see [database quota](database-quota.md) first, since the
  incident of 2026-11-25 was exactly this. Otherwise the Neon console shows the project's state;
  the control plane holds back by itself while the database struggles
  (`ControlPlane.Backpressure`) and resumes by itself when it answers.
- The machine is stopped: `fly machine list -a hephaestium-control-plane` and
  `fly machine start <id> -a hephaestium-control-plane` *(unverified: the Fly commands are from
  its CLI as remembered; `fly machine --help` is authoritative)*. `fly.toml` keeps one machine
  running, so a stopped machine is itself a finding to write up.
- Webhooks that arrived while it was down: from the GitHub App's Advanced tab, Recent
  Deliveries, redeliver the failed ones (the hosted runbook, "A webhook delivery"). The hourly
  backstop passes also pick up what was dropped.

## How to know it is fixed

- The next probe passes (run the workflow by hand from Actions to not wait), and the script
  prints that the control plane answers and its database answers.
- `fly status` shows both checks passing.
- The Workers page shows an executor connected now, and the ticket the probe opened is closed
  by a person.

Then write it up from `docs/postmortems/TEMPLATE.md`.
