# Workers absent

Work has waited in the queue for more than 15 minutes and no executor of the person who
approved it has been there lately. An executor counts as there if one of that login's device
tokens, not revoked, has claimed within the claim wait and 30 seconds over (`DeviceTokens.connected?`).
Evaluated by `ControlPlane.Alerts`.

## What it means

Nothing runs. Approved tickets wait; reviews and revisions of open pull requests wait. Causes
seen or implied by the code: the worker is not running, its device token was revoked or is not
accepted, the machine is asleep or offline, or the worker is refusing claims because its disk is
under the floor (it says nothing to the control plane then, so it looks the same as being gone).

## How to confirm

1. The Workers page: each token and whether it is connected now.
2. The Queue page, or `GET /api/queue`: which runs wait and why. A ticket waiting with no worker
   says so.
3. On the machine, the worker's own output. Lines that matter:
   - "the control plane does not accept the device token: it was revoked or is not one it made"
   - "not claiming: N bytes free under the runs directory is below the floor of M bytes ..."
     (see [disk](disk.md))
   - "could not claim (...); trying again in N seconds" (the control plane or network is the
     trouble; see [control plane down](control-plane-down.md))

## What to do

- Not running: `heph worker --control-plane https://<host>` with the token saved to
  `~/.config/hephaestium/worker-token` (the hosted runbook, "heph worker enrols and makes a
  first claim", which also says where its agents run: `--container IMAGE`, or `--uncontained`; a
  worker with neither claims work and fails every workload at once). If the worker will use a private repository, `gh auth setup-git` has been run on
  the machine.
- Token refused: make a new one on the Workers page; it is shown once.
- Disk: free space as in [disk](disk.md).
- The approver's login has no worker, and another person's worker cannot take the work: work is
  claimed only by an executor of the person who approved it. Either start that person's worker
  or have the ticket approved again by someone with one.

## How to know it is fixed

- The Workers page shows the token connected now.
- A waiting run is claimed, and `GET /api/alerts` no longer lists `workers_absent` (it is
  evaluated on every read, so there is no memory to wait out).
