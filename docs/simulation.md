# Simulating many workers, and auditing the whole history

Reading code found a duplicate delivery of an epic that no test had tried. A test tries the cases
its author thought of; a simulation runs many workers at once against the real control plane, makes
things go wrong at random, and then reads the whole history for what must never be true. This page
says what the simulation claims before it is run, how it is built, how to run it and how to read
what it says. The shape is taken from the simulation report of
[AgentLane](https://github.com/thetrueshags/AgentLane) (`sim/EVAL_001.md`): hypotheses written
first, N agents, injected crashes and bad landings, an audit of the history.

## The hypotheses, written before the harness

Each is a sentence that is either true of a whole history or false, and each is an audit check in
`control-plane/test/support/sim/audit.ex` that reads the database after the run.

| # | Hypothesis | Audit check | Fails when this is planted |
| --- | --- | --- | --- |
| 1 | **At most one delivery workload exists for each epic.** | `one_delivery_per_epic` | `epic_index_removed`: the unique index that refuses a second delivery is dropped |
| 2 | **No lease is held, and no request is accepted, past its expiry**, whether or not a sweep has noticed. | `no_lease_past_expiry` | `lease_expiry_skipped`: a lapsed lease can never be let go, as if the sweep skipped expiry |
| 3 | **No ticket has two live runs at once**, at any instant of the history. | `no_ticket_with_two_live_runs` | `branch_rule_bypassed`: a worker takes a workload without the one-live-run rule |
| 4 | **Every merged change is recorded once, as merged, and every merge that turns the default branch red is followed by exactly one revert or exactly one notice.** | `merges_recorded_once`, `red_main_answered_once` | `recording_skipped`: no webhook and no poll records a pull request; `notice_unclaimed`: a red main is told without the claim, so two callers each make a ticket; `red_main_ignored`: nothing answers it |
| 5 | **No spend is counted twice**: what a run reported is in the ledger once, and what no run reported is not. | `spend_counted_once` | `spend_written_twice`: a run's spend is also written under a second source |
| 6 | **No workload is lost**: every workload that was made ends in a terminal state; none is left claimed, queued or pushed. | `no_lost_workload` | `settle_skipped`: the pass that opens pull requests never runs |

Hypothesis 2 is two checks in one place: the lease rows (no active lease whose end has passed once
the sweep has run, which is what a dead worker's lease must come to) and the journal (a request
from a worker whose lease the clock ended was refused, never accepted, even before a sweep). The
second is the rule the leases module states: a lease is good by the clock at the moment of each
request, never by whether a sweep has noticed.

Hypothesis 3 is checked twice: after every tick, and over the whole history by the span of each
run, from its claim to its end (`claimed_at` to `finished_at`), so that two runs that overlapped
between two samples are still found.

A check that has never failed proves nothing, so `control-plane/test/sim/audit_test.exs` runs the
simulation against each planted fault (the last column) and requires the matching check to fail. A
check that is silent on a broken system is the worst result a simulation can give. A plant breaks
something in the database (an index, a trigger) or in how the simulation uses the control plane; it
is taken out again when the run ends, and a test shows it is.

## What runs, and what stands in

The harness is ExUnit-driven and lives in `control-plane`: `test/support/sim.ex` and
`test/support/sim/`, with the tests in `test/sim/` tagged `:sim`.

**Real:** Ecto and the database; `Leases` (claim, events, heartbeat, record, give back, the
sweep), `Scheduling`, `Workloads` (the claim lock, the one-live-run rule, the delivery of an epic),
`Settle.open_pending` and `Settle.open_pushed`, `PullRequests` (the record that webhooks and the
poll write), `Recovery` (the restart that lets go a claim a killed pass left), `Notices` and
`NoticeClaim`, `LaterFixes`, the ledger, and the executor link's routes, called through `Plug`
(`ControlPlane.Api.Router`), so what runs is the real routes, authentication, lease check and
ingestion without a socket.

**Stands in:**

- The workers: `ControlPlane.Sim.Worker`, a token and a plan. Each tick it does one thing for each
  run it holds, or claims when it holds none, by the requests the real executor makes.
- The code host and the tracker: `ControlPlane.Sim.GitHub`, one process holding the pull requests,
  the commits of the default branch and the tickets made. It answers through
  `ControlPlane.Sim.CodeHost` and `ControlPlane.Sim.Tracker`, configured for the one repository
  `sim/repo`. It can fail as GitHub does: a 502, a slow answer, a 502 after the pull request was
  made, a 422 that one already exists, and the death of the process that was making the call.
- The person: merges an open pull request, sometimes turning the default branch red, and answers a
  red default branch by a revert or by a notice told once.

### Time

A run is a count of ticks. The control plane reads the real clock for its leases, so the world's
clock passing a lease's end is done by moving that lease's end into the past, as a laptop closing
would let it pass; the lease code is not changed to take a clock. The poll that repairs a missed
webhook takes the time it is asked at, so it is asked as of two hours later. Nothing the
simulation writes depends on the date or the time of day.

### The seed, and what repeats

Every random choice is a pure function of the seed and a label that names the choice
(`ControlPlane.Sim.Rng`): which fate a worker's third claim has, which call to the code host fails,
which tick a pull request is merged on and whether it turns the default branch red. So the same
seed gives the same plan.

What does not repeat is how the concurrent parts interleave, and that is deliberate: every idle
worker claims at the same moment, three passes race to make one epic's delivery, two webhooks and a
scheduled pass race to record one pull request. Which worker wins a race, and so which ticket it
is given, can differ between two runs of one seed. The audit must hold whatever the interleaving,
so a violation is real whichever way the race went; the seed gives the plan to look at it with, and
the report names it.

### The faults

| Fault | Where it is injected |
| --- | --- |
| A worker dies after claiming | fate `die_after_claim`; the lease is never renewed |
| A worker dies in the middle of a run | fate `crash_mid` |
| A worker goes silent and returns late | fate `silent_late`: it sends its finish and its record after its lease ended and must be refused |
| A run pushes and never opens a pull request | fate `push_no_pr`: it ends with a pushed branch, and the settle pass opens the pull request, against a code host that fails |
| A merge turns the default branch red | three in ten merges; the person then reverts, or tells once, with three callers racing to tell |
| Two webhooks and a scheduled pass race on one epic | three passes race to make an epic's delivery (`create_assembly`), then two webhooks and a scheduled pass race to open its pull request; and on each merge two webhooks and a scheduled poll race to record it |
| A lost connection during a settle | the code host makes the pull request and the answer is lost (`lost_response`); a settle pass is killed in the middle of its call (`killed`) and the control plane restarts; a worker sends the same events and the same record again after a lost answer (`lost_connection`) |
| A worker claims twice | one in twenty claims is made twice at once by one worker |
| Two workers racing one claim | every idle worker claims at the same moment, every tick |
| A lease expiring while a gate runs | fate `gate_lapse`: the lease ends after the gate began and the gate's end is refused |
| A record sent twice at once | fate `double_record` |

A worker that dies is back some ticks later with the same token and no memory of what it held.
A second workload is made for a third of the tickets, so that a ticket is approved again while its
first run is under way and the second must wait.

## How to run it

The database is the control plane's test database, and the simulation commits what it writes (it
needs real connections to race) and empties its tables when it starts and when it ends. Use a
database of your own so that nothing else runs in it at the same moment:

```sh
export DATABASE_URL=ecto://throwaway:throwaway@localhost:54329/hephaestium_test_sim
cd control-plane
mix test test/sim          # the small size: 2, 4, 8 and 12 workers, a fixed seed, about 10 seconds
mix sim                    # the full size: three seeds at each of 2, 4, 8 and 12 workers, about 40 seconds
HEPH_SIM_SEED=2 HEPH_SIM_WORKERS=8 mix sim     # one run again, at full size
```

The small size runs in the default suite (`mix test`). The full size is selected by
`HEPH_SIM_SIZE=full`, which `mix sim` sets, and writes its reports to
`control-plane/sim/reports/`, one `full-seed<seed>-w<workers>` pair of files for each run: a JSON
document and a short text. Both name the seed. Runs of other sizes write nothing unless asked
(`report_dir:`).

A run at the full size is 12 tickets for each worker, 4 epics and 120 ticks, with 15 in 100 of the calls that can fail
failing. The small size is 4 tickets for each worker, 2 epics and 24 ticks.

## How to read a result

```
hypotheses held: 7 of 7

held     one_delivery_per_epic: ...
VIOLATED no_lost_workload: ...
           - workload <id> of ticket 1 was made and is left pushed
```

- **held** means the check found nothing in the whole history of that run. It is a statement about
  that run: the plan and the interleaving it had. It is evidence in the measure of the faults the
  run met, which the counts below the verdicts state (fates, lapses, faults injected, races, red
  merges, reverts). A hypothesis whose fault the run did not meet is not shown by that run.
- **VIOLATED** lists what the check found, with the ids to read in the database. Repeat the run
  with the seed and the worker count the report gives. A violation is a defect in the control plane
  or a wrong stand-in: read which before anything else. A stand-in that cannot be wrong is not a
  stand-in.
- The counts say what the run did: how many workloads ended in each state, how many claims were
  granted, which fates were drawn, how many requests got which status (a 409 is a worker that did
  not hold its lease, as meant), how many leases the clock ended, which faults the code host
  injected, how many pull requests merged, how many merges turned the default branch red and how
  each was answered, the outcome of each race, and how many settle passes were killed.

A report that says "held" and whose counts show no worker died proves nothing about dead workers.

## What it does not show

- The stand-in code host proves the control plane's logic against the shapes GitHub answers in. It
  does not prove that GitHub answers that way. Its open-a-change call mirrors what the real adapter
  does (it looks for the branch's pull request in every state before it makes one) and does not run
  it; the adapter's own lookup is tested against the `gh` stand-in. The simulation has no person who
  closes a pull request without merging it, so that half of the lookup is shown only by the
  adapter and settle tests.
- Nothing watches the default branch for red. Hypothesis 4's second half is therefore about the
  routes that exist: a revert is recorded once (`LaterFixes`) and a notice is told once
  (`Notices`, `NoticeClaim`). The person who answers a red default branch is the simulation's, so
  the check shows that an answer is never lost or doubled, not that the control plane notices.
  Nothing in the control plane finds a red default branch by itself.
- An epic's delivery is made with `Workloads.create_assembly` directly, where the control plane's
  `Integration.assemble` first builds the workload with the `heph` program. The race is in the
  database, which is what is run.
- Leases use the real clock, as above; the sweep and the claim run at the moments the simulation
  chooses and at the same moment as requests, not on the timer.
- Spend is written by keeping a record, which is the one path to the ledger.
- It is not a soak. A soak is a stretch of unattended running of real workers and real work;
  this is a short run of invented ones, and passing it does not raise the slots (see
  [isolation](isolation.md#raising-the-parallelism)).

## What it found

The first full runs (`control-plane/sim/reports/full-seed1-w2.txt` to `full-seed3-w12.txt`: three
seeds at each of 2, 4, 8 and 12 workers) held all seven hypotheses. The same checks held on 124
further small runs at 25 in 100 calls failing, with seeds 100 to 130 at each worker count.

It found one defect and one thing that is not.

**Found and fixed: a pull request merged before the control plane recorded that it was opened.**
The code host makes a pull request and the answer is lost; the run's branch stays pushed with no
pull request recorded, and the next pass finds the pull request and records it. If a person merged
it first, the adapter, which then asked only for open pull requests, found none and asked for a
new one. In the simulation GitHub answers 422 (no commits between the branches), so the run stayed
pushed for ever and the merged pull request was never recorded: the checks `merges_recorded_once`
and `no_lost_workload` failed. The alert `pull_request_not_opened` would have said so after half
an hour. It repeated with seed 5 and 2 workers (3 of 3). The adapter now looks the branch's pull
request up in every state (an open one if there is one, else the most recently made), so a merged
one is recorded and its run settles as done, and a closed one that was not merged is recorded and
its run settles as abandoned, with no second pull request opened. The regression test is "a pull
request merged before its opening was recorded is still recorded, and its run ends" in
`test/sim/sim_test.exs`, and its run is kept as
`control-plane/sim/reports/regression-merged-before-recorded-seed5-w2.txt`. The adapter itself is
tested against the `gh` stand-in (`test/control_plane/open_change_lookup_test.exs`). Whether GitHub
answers 422 for a second pull request on a branch that was squash-merged is still the stand-in's
assumption and is not verified here; the fix does not depend on it, because no second request is
made.

**Not a defect: a settle pass can meet a pushed run before its record.** The executor says it
pushed in an event and sends the record after, so a pass between the two finds a pushed workload
with no record and logs "the record keeps no pushed branch", releases the claim and tries again at
the next pass. It heals, and the log line is an error that is not one.

## Keeping it honest

- A new hypothesis is written in the table above first, with its plant, then built.
- A defect the simulation finds is reported with the seed that repeats it. It is fixed with a
  regression test that was red first. A defect whose fix is a decision is kept as an open ticket
  and listed above until it is made; no test is left failing in the default suite.
