# Disk without room

The disk the control plane's own runs are written to has less free space than its floor
(`HEPH_MIN_FREE_MB`, default 10240 MB; 0 turns the check off). `ControlPlane.Disk` reads it with
`df` on the nearest existing directory of the runs directory (`HEPH_RUNS_DIR`, else under
`~/.local/state/hephaestium/runs`).

## What it means, and what it does not see

Where the control plane runs the work itself, a run is not started while the disk is under the
floor: it stays queued and is tried again in a short while. Where executors on developers'
machines run the work (the hosted setup, `HEPH_EXECUTOR_LINK=workers`), this is the machine of
the control plane, not the workers'. A worker under its floor
(`--min-free-gb`, `HEPH_WORKER_MIN_FREE_GB`, default 5 GB) takes no claim, and tells the control
plane once when it starts refusing and once when it claims again (`POST /worker/disk`). While it
refuses, this alert names the worker and its free space and floor, the workers page shows it refusing with the same figures (and, once it claims again, when the refusal began and ended), and a ticket whose every worker refuses is shown as stalled with them; [workers absent](workers-absent.md)
may fire beside it, since a refusing worker claims nothing. The worker also tells the control plane what each clean-up of finished runs' workspaces removed and freed (`POST /worker/cleanup`), and the workers page shows the last one beside the disk: a refusing worker whose clean-up freed nothing has its space somewhere other than the workspaces of finished runs it may remove. The disk-full incident of 2026-11-25 was the workers' disk: 95
workspaces of runs that had not completed held 92.5 GB, and runs began failing with "No space
left on device".

## How to confirm

- The control plane's disk: `fly ssh console -a hephaestium-control-plane`, then `df -Pk` on the
  runs directory *(unverified: that the image has `df` and a shell; it is Debian-based and the
  runbook already relies on `fly ssh console`)*.
- A worker's disk: its log says "not claiming: N bytes free under the runs directory is below the
  floor of M bytes" once when it starts refusing, and "claiming again" when it resumes. `df -h` on
  the runs directory, `du -sh ~/.local/state/hephaestium/runs/*` shows which runs hold it.

## What to do

1. Workspaces of finished runs are removed by the worker after `--keep-runs-hours` (default one
   hour); a run that ends without completing loses its build output at once; a run that left no
   record is removed once nothing holds it. If space is still short, those are not working, and
   that is a finding.
2. Remove by hand only workspaces of runs that are finished and that no lease holds: a
   directory under the runs directory whose run is still being worked on is live. On 2026-11-24
   253 unreferenced workspaces were deleted by hand to recover 38 GB.
3. Test databases that runs were given are named `heph_<run id>` and are dropped when the run
   ends and when the worker starts. Never drop a database by a pattern wider than
   ``like 'heph\_%'``: `heph%` also matches the developer's own `hephaestium_dev`.
4. Lower the floor only knowing what a run needs: 5 GB is about five of the 0.97 GB averages
   measured on 2026-11-25, not a measured peak.

## How to know it is fixed

- `df` shows more free than the floor; the worker logs "claiming again".
- `GET /api/alerts` no longer lists `disk` and the Workers page shows the executor connected
  again; a queued run is claimed.
