# Release-gate replay, second run, 2026-12-08

The same paid replay as `../gate-2026-12-08/`, made again because the branch moved after the first:
the Athenaeum pin and crate went to v0.36.0, so the first report no longer named the branch head.
This one names the new head, and `evals/gate-report.json` is its report (it replaced the first
report; the first run's results and text are kept in `../gate-2026-12-08/`). Heph only; nothing
from The Stacks; no `HEPH_*` switch set.

## What ran

- Candidate: `62dd57a5913e490620692021e11bd31618463331` (head of `epic/group-1-2-3-4-5`), executor
  built in release mode from that tree.
- Current release: `v0.125.0` (`86359c78dcb2b000c8cb11530a98e599492bc639`, also `origin/main`). The
  executor built for the first run was reused: its worktree was still at that commit, clean, and the
  binary intact.
- Agent: Claude Code 2.1.339 with `sonnet` for both arms (the run records name `claude-sonnet-5-5`).
- Corpus: `evals/synthetic` (frozen 2026-12-05), all 13 entries, 3 repeats, 78 runs, same flags as
  before except `--budget-usd 12`. No pilot (the first run's cost per run was the guide).

## Spend

Harness figure $4.987 of the $12 bound; the run records sum to $4.987 (every run recorded a cost, so
there is no cap charge this time). Together with the first run's $6.17 (harness) the two replays are
about $11.2. Costs are the runtime's list-price estimate, not a bill.

## Result

```
delivery rate          candidate 1.000   current 1.000   +0.000  [+0.000, +0.000]  (n = 12)
lens precision         candidate 1.000   current 1.000   +0.000  [+0.000, +0.000]  (n = 5)
lens recall            candidate 0.905   current 1.000   -0.095  [-0.250, +0.000]  (n = 5)
cost per run (USD)     candidate 0.064   current 0.064   +0.4%   [-7.7%, +10.5%]   (n = 13)
duration per run (s)   candidate 20.8    current 19.4    +7.2%   [-0.9%, +16.9%]   (n = 13)
```

The gate passed. Lens recall is "not shown worse": its interval includes a drop beyond the allowed
0.10 as well as no drop. `report.txt` and `gate.txt` are the harness's own output, unedited.

## Against the first run (same entries, same arms, same agent)

- Delivery: the first run had two failed `current` runs (0.944); none failed this time, so both arms
  delivered every run (1.000).
- Recall: the same point difference, -0.095, as the first run. The candidate's recall is 0.905 here
  (0.762 before) and the current release's is 1.000 (0.857 before). The candidate's misses here are
  one run: `r-2` repeat 2 completed and reported no blocking finding. The two arms agreed on every
  other review run. This is one model run differing from the others on the same entry, and the
  sample (five entries) cannot say whether it is a difference between the arms.
- Precision: 1.000 both arms, as before. Cost per run: $0.064 both, as before.
- Duration: the first run's durations were longer, with a candidate faster than current by 18.6%
  (interval wide); here the candidate is 7.2% slower (interval includes none). Durations move with
  load on the machine and the network; neither run shows a difference.

## The failed runs of the first run, examined

No run failed this time. The two that failed in the first run (`current` `r-2` repeat 2 and `r-3`
repeat 2) were looked at in their run directories: both events files end with the finish "the agent
exited with code 1" and the executor log holds nothing more. `r-3` repeat 2 had only heartbeats for
about seven minutes (15:54 to 16:00) and no model event at all before it ended, which fits a stalled
connection to the model rather than a fault of the lens or the executor; its cost was reported as an
empty record. `r-2` repeat 2 ran for six minutes, its last events were a cost record and then the
exit. The agent's own reason was not captured, so the cause is not proven; a network interruption
during the first run is the likely one, and it did not recur here.

## What this does and does not show

As for the first run: on thirteen small planted entries, one model, three repeats, the candidate
was not shown worse on any gated figure. Five entries cannot tell no change in recall from a
ten-point drop, and the candidate's point estimate is again the lower. The synthetic corpus is
planted by the harness's authors over a small Python library and says little of other stacks. The
thresholds were not changed and no override was used.
