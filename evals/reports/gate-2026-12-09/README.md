# Release-gate replay, 2026-12-09

The paid replay of `../gate-2026-12-08c/`, made again on the merged `main`, because squash merging
removed the commit that report named and it carried no `shipped_digest`. `evals/gate-report.json`
is this run's report and is the first to carry the digest of the content it measured. Heph only;
nothing from The Stacks; no `HEPH_*` switch set.

## What ran

- Candidate: `abd503b565313982967a7092edce8d89a111b83a` (`main` after #595), executor built in
  release mode from that tree. Athenaeum pin v0.36.0.
- Current release: `v0.125.0`, executor from `scripts/install-release.sh`.
- Agent: Claude Code with `sonnet` for both arms.
- Corpus: `evals/synthetic` (frozen 2026-12-05), 13 entries, 3 repeats, 78 runs, `--budget-usd 8`,
  `--run-budget-usd 1.00`.
- Spend: $5.00 by the harness (a list-price estimate, not a bill).

## Result

The gate passed. Delivery rate and lens precision are 1.000 for both arms; cost per run +2.2% and
duration +1.1%, neither shown different.

**Lens recall is lower for the candidate and the report says it is shown different:** candidate
0.571, current 1.000, change -0.429, 95% interval [-0.778, -0.067] over 5 entries. The gate passes
it as "not shown worse" only because the interval's upper end, -0.067, is inside the 0.10 drop the
thresholds allow; the interval also includes drops beyond 0.10.

## What the candidate's missed reviews were

Seven of the candidate's 18 review runs (`r-5` repeat 1, `r-6` repeats 1 to 3, `r-1` repeats 2 and
3, `r-2` repeat 2) gave no finding; the current release's 18 gave findings in every run. In the runs
read (`r-1` repeat 2 and 3, `r-5` repeat 1, `r-6` repeat 2) the review says `origin/main` and `HEAD`
are the same commit, so there is nothing to review, and approves. The earlier report (2 of the
candidate's runs, the same words) had the same cause and was put down to the fixture's HEAD.
Seven of 18 against none of 18 is not run-to-run noise alone: something differs between the
arms in what the review is given. It was not looked into here. The hook and the path check of
#590 and #593 are in the candidate and not in the current release, and a review run that finds its
diff empty may be what they changed, or a difference in how the two executors prepare the
workspace. This is the first thing to look at before trusting recall as a measure of the lens.

`report.txt` and `gate.txt` are the harness's own output, unedited; `results.json` is the harness's.
