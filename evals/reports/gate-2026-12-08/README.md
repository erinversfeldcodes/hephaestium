# Release-gate replay, 2026-12-08

A paid replay on the frozen `evals/synthetic` corpus, made by hand, and the gate report it produced
(`evals/gate-report.json`). Heph only; nothing from The Stacks; no `HEPH_*` switch set.

## What ran

- Candidate: commit `1a640453ff4074f17aa35c8011989928c793a486` (head of `epic/group-1-2-3-4-5`),
  executor built in release mode from that tree.
- Current release: `v0.125.0` (the latest release tag, which is also `origin/main`,
  `86359c78dcb2b000c8cb11530a98e599492bc639`), executor built in release mode from a second worktree.
- Agent: the one the executor is configured with, Claude Code 2.1.339 with the repository default
  model `sonnet`, for both arms.
- Corpus: `evals/synthetic`, frozen 2026-12-05, all 13 entries: seven implementation entries
  (`s-001` to `s-007`, `s-007` is expected to end blocked) and six review entries with the python
  lens (`r-1` to `r-5` with planted defects, `r-6` clean). One corpus only, because the gate report
  names a single frozen corpus and the release check matches it to one `frozen.toml`; the
  pre-epic and review corpora were therefore not used. The synthetic corpus alone holds enough of
  both kinds for every figure (five or more paired entries each).
- Replay: two arms, `--repeat 3`, 78 runs, `--budget-usd 20`, each run capped at $1.00.
- Pilot: `s-001` and `r-1` on both arms, one repeat (4 runs), in `pilot/results.json`. It cost
  $0.239, about $0.06 a run. A full pass of 26 runs would be about $1.6, so three repeats (78 runs,
  about $5) fit the $25 bound with more than a 20% margin. The pilot's runs are not part of the gate.

## Spend

| phase | harness figure | run records |
| --- | --- | --- |
| pilot | $0.239 | $0.239 |
| gate replay | $5.931 | $4.931 |
| total | $6.17 | $5.17 |

The harness charged one run that recorded no cost (`current`, `r-3`, repeat 2) its whole cap of
$1.00, which is the difference. The real figure is at most a few cents more than the records. The
bound was $25 (stop at $24); it was not approached. Costs are the runtime's list-price estimate, not
a bill. After a break in the network connection during the work, a check found no replay, executor or agent
process left running; the suite had finished, and no run was started twice.

## Result

```
delivery rate          candidate 1.000   current 0.944   +0.056  [+0.000, +0.139]  (n = 12)
lens precision         candidate 1.000   current 1.000   +0.000  [+0.000, +0.000]  (n = 5)
lens recall            candidate 0.762   current 0.857   -0.095  [-0.286, +0.133]  (n = 5)
cost per run (USD)     candidate 0.064   current 0.064   +1.2%   [-5.9%, +8.8%]    (n = 13)
duration per run (s)   candidate 29.9    current 36.8    -18.6%  [-56.7%, +27.0%]  (n = 13)
```

The gate passed. Four figures are within their thresholds. Lens recall is "not shown worse": its
interval includes a drop beyond the 0.10 the thresholds allow as well as no drop, so the sample
cannot tell them apart. `report.txt` and `gate.txt` are the harness's own output, unedited;
`results.json` is its results file (the arms' executor paths are in the scratch area of the
session that built them).

## What this does and does not show

- It shows that, on thirteen small planted entries, with one model and three repeats each, the
  candidate was not shown worse than `v0.125.0` on any gated figure.
- It does not show the candidate is as good on recall: five entries cannot tell no change from a
  ten-point drop. The candidate's recall point estimate is lower.
- Two `current` runs failed with "the agent exited with code 1": `r-2` (one repeat) and `r-3` (repeat 2,
  448 s, no cost recorded). The cause was not examined (a network interruption is possible, not
  shown). They were not re-run and they count against the current release's delivery rate (34 of 36
  runs, 0.944); the candidate had none.
- Planted entries are plain cases written by the harness's authors, over a small Python library;
  they say little about other stacks or real tickets. The 30 verified pre-epic entries and the
  integrity review corpora were not replayed.
- The thresholds were not changed and no override was used.
