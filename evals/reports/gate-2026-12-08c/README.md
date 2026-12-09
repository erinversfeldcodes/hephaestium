# Release-gate replay, third run, 2026-12-08

The same paid replay as `../gate-2026-12-08b/`, made again because the history of the branch was
rewritten (a commit subject was reworded, which changed every commit id from the lenses-v2 commit
on) and the baseline check was fixed in code (`crates/heph/src/baseline.rs`: files under
`evals/<corpus>/fixtures/` are no longer counted as ecosystems). The earlier report named a commit
that no longer exists and code changed after it, so a release would have refused it.
`evals/gate-report.json` is this run's report and replaced the earlier one; the first two runs are
kept in `../gate-2026-12-08/` and `../gate-2026-12-08b/`. Heph only; nothing from The Stacks; no
`HEPH_*` switch set.

## What ran

- Candidate: `969fccaf9267b480c414bb3f67429b905e4ead87` (head of `epic/group-1-2-3-4-5`), executor
  built in release mode from that tree. Athenaeum pin v0.36.0, as in the second run; the code
  differs from the second run's candidate only by the baseline fix.
- Current release: `v0.125.0` (`86359c78dcb2b000c8cb11530a98e599492bc639`), executor rebuilt from the
  tag's worktree (the earlier binary had been deleted).
- Agent: Claude Code 2.1.339 with `sonnet` for both arms.
- Corpus: `evals/synthetic` (frozen 2026-12-05), all 13 entries, 3 repeats, 78 runs, same flags as
  the second run except `--budget-usd 8`.

## Spend

Harness figure $4.979 of the $8 bound; the run records sum to $4.979 (every run recorded a cost).
Costs are the runtime's list-price estimate, not a bill.

## Result

```
delivery rate          candidate 1.000   current 1.000   +0.000  [+0.000, +0.000]  (n = 12)
lens precision         candidate 1.000   current 1.000   +0.000  [+0.000, +0.000]  (n = 5)
lens recall            candidate 0.810   current 1.000   -0.190  [-0.303, +0.000]  (n = 5)
cost per run (USD)     candidate 0.063   current 0.064   -1.8%   [-8.7%, +6.3%]    (n = 13)
duration per run (s)   candidate 17.2    current 16.9    +2.0%   [-6.6%, +11.4%]   (n = 13)
```

The gate passed. Lens recall is "not shown worse": its interval includes a drop beyond the allowed
0.10 as well as no drop, so five entries cannot tell the two apart. `report.txt` and `gate.txt` are
the harness's own output, unedited.

## Against the second run (same entries, same arms, same agent)

- No run failed, in either run. Delivery 1.000 for both arms, as in the second run.
- Precision 1.000 and cost per run $0.064 and $0.063, as before; duration within a few percent, no
  difference shown.
- Recall: the candidate's point estimate is lower than before (0.810, against 0.905 in the second
  run and 0.762 in the first), the current release's is 1.000 as in the second run. The candidate
  gave no blocking finding in two runs of five-entry reviews: `r-1` repeat 1 and `r-2` repeat 3.
  In both the run records show the same thing: the review saw an empty diff (the fixture's HEAD is
  its base, so `git diff origin/main...HEAD` prints nothing), concluded there was nothing to review
  and approved, and did not read the files. In its other runs, and in all the current release's
  runs, the agent noted the empty diff and then read the files and found the defects. So the misses
  are the model sometimes stopping at the empty diff, not a reading of the files that found nothing.
  Nothing in the code changed between the second and third runs that touches the review, so this is
  most likely run-to-run variation of the model; with 3 repeats of one model and five entries, that
  cannot be separated from a real difference of the candidate, which is why the gate says "not shown
  worse" and not "within the threshold". The same behaviour appeared once in the second run (`r-2`
  repeat 2, candidate).

## What this does and does not show

On thirteen small planted entries, one model, three repeats, the candidate was not shown worse than
`v0.125.0` on any gated figure. It does not show that recall is unchanged: its point estimate is
consistently the lower and the interval reaches past the threshold. The synthetic corpus is planted
by the harness's authors over a small Python library and says little of other stacks. The
thresholds were not changed and no override was used.
