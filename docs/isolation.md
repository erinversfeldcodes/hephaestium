# What parallel and unattended runs share, and what keeps them apart

Runs that go at once share one machine, one control plane and one code host, and each of the
things below has caused an outage when it was shared without a bound. Each is named with how it
is isolated or bounded now, and where that is shown. What a day of running shows of all of it is
`GET /api/soak` (see the end).

| Shared | Isolated or bounded by | Shown by |
| --- | --- | --- |
| **Processes** | Layer 3 of [the guardrails](guardrails.md#3-filesystem-and-processes) states how each command's processes are bounded and stopped, and what it does not stop. | the guardrails document |
| **CPU load**: a test shown under load | `heph load` bounds it: 120 seconds each and 5 minutes in a run, at most half the cores at the lowest priority, none on a machine already loaded, and it ends with the command that asked for it. Once a run has had its 5 minutes the helper refuses further load: the command still runs, without load, and the refusal is in the record and the pull request. The commands that make load otherwise (`yes`, `stress`, endless loops) are refused to the agent by its runtime's deny list, which matches the start of a command and so is a best effort: the bound that holds is the helper's own. | `crates/heph/tests/load.rs`, `crates/executor/tests/load_run.rs` |
| **The database a test needs** | A run is given a database of its own on a server that holds nothing else, made and dropped with the run, and a role that can drop nothing it did not make. A run that only reads is given none. The cluster's lock is waited for within a bound, and every command on it has one. | ADR 0043; `crates/heph/tests/run_database.rs`, `crates/heph/tests/worker.rs` |
| **The disk** | A workspace is the run's own directory and is removed when the run completes, and kept for an hour otherwise; the machine's free space is looked at before a claim, and a worker below its minimum takes none; the shared tool caches are filled from and published back within a size limit. | `crates/heph/tests/worker.rs`, `crates/heph/tests/caches.rs` |
| **Branches** | A ticket has one implementation or revision queued or running at a time, and a newer request replaces the queued one; its branch is its own (`heph/<ticket>-…`, and `-restart-<n>` when it is started again), pushed plain, never forced, so a branch that has moved is refused and merged in. | `control-plane/test/control_plane/scheduling_test.exs`, `resume_test.exs`; `crates/executor/tests/deliver*.rs` |
| **What is open**: how many tickets are in hand | New tickets start only within a limit on open ones (a multiple of the connected slots, `HEPH_OPEN_LIMIT_MULTIPLIER`), nothing starves, and a person's move is respected. | ADR 0046; `scheduling_test.exs` |
| **The network** | Layer 4 of [the guardrails](guardrails.md#4-network) states the internal network and its proxy. | the guardrails document; `scripts/container-network.sh` |
| **Where an agent runs** | An unattended worker runs agents only in a container unless it was started `--uncontained` ([ADR 0064](adr/0064-an-unattended-worker-runs-agents-only-in-a-container-unless-told-otherwise.md)); it starts the executor with `--require-container`, which fails a workload before its agent starts when no image is set. `heph run` runs wherever it is run and says that the agent has no boundary when no container is set. Layers 3 and 4 of [the guardrails](guardrails.md) say what a container holds. | ADR 0064; `crates/heph/tests/worker.rs`, `crates/heph/tests/run.rs`, `crates/executor/tests/container.rs` |
| **Credentials** | Layer 5 of [the guardrails](guardrails.md#5-secrets) states what an agent can learn of the credentials that exist. | the guardrails document |
| **A repository's stack**: a service a journey is driven through | Stack commands run on the host, in the run's workspace, as the worker's account, and **not in the container** the agent and the gates run in: the container has no way to start a service beside itself. What bounds them is the manifest's own timeouts and what is left of the run's time, the variables the stack names and no others, and a stop that always runs. A command's processes are stopped when it ends, so a service that has to outlive `start` is handed to something that is not its process group (a container daemon, `setsid`). A machine says which services it can provide with `HEPH_STACK_SERVICES` (see below); a stack that needs one it does not provide is skipped, with the reason. Two runs on one machine share its ports and its daemon. | `crates/executor/tests/stack.rs`, `stack_run.rs` |
| **The control plane's database** | When it struggles, nothing new is taken on and the wait grows only once for each wait that ends; how long each outage lasted is logged. | `control-plane/test/control_plane/backpressure_test.exs` |
| **The code host** | The control plane acts as an App with a token of its installation on each repository, short-lived and renewed, rather than as a person. | `control_app_test.exs`, `github_acts_as_app_test.exs` |
| **A worker's slots** | The control plane counts a worker's slots at no more than a soak has shown safe (`HEPH_PROVEN_SLOTS`), and at one until that is set. | `control-plane/test/control_plane/soak_test.exs` |

## What a machine says it can provide to a stack

A manifest's `[stack]` names the services it needs (`services = ["docker", "browser"]`) and the
variables it needs (`requires`). A worker's machine says which services it provides with
`HEPH_STACK_SERVICES`, a comma-separated list of the same names, set in the environment of the
worker, which starts the executor with its own environment less its tokens and the run database's
variable. It is unset on a machine
that provides none, and then every stack that names a service is skipped, with the services the
machine provides said in the reason, and never started halfway. The names are the repository's
and the machine's to agree on; nothing checks that a name is true, so a machine lists only what it
has. A stack with no `services` runs wherever the other gates pass.

## Raising the parallelism

Slots are raised only after a soak passes. A soak is a stretch of unattended running, a day at
least, of the number of slots to be raised to. `GET /api/soak?hours=24&slots=N` (behind the
login) reads what the control plane kept over the last hours and says:

- how many runs there were and the most that were under way at once;
- each **collision**: a run that failed over something it shares (a branch that moved, a database
  or a workspace that already existed, a full disk, a lock or an address in use);
- each **loss**: a run lost because its executor or the control plane stopped, or put back on the
  queue;
- each **intervention**: a run a person cancelled, a ticket started again, a move in the queue.

The rule for passing, and that `HEPH_PROVEN_SLOTS` is set to N only then, is
[ADR 0068](adr/0068-a-soak-raises-the-slot-cap-by-a-written-rule-and-a-release-is-gated-on-the-red-team-run.md); a worker is counted at one slot until it is set.

What a soak has not yet shown is not shown here: no day has been run. The report and the cap are
built and tested against made-up days, and no day of real runs has passed.
