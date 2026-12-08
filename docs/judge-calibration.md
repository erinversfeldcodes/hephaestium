# How the model judges are measured, and where the figures are read

This adds to the record of how the judges are calibrated. It states what the built system does
where that went unsaid, and it changes none of what was decided.

## What a person is offered to label

- a finding a lens raised (the lens says the change fails; the person says whether it does);
- an approval a lens gave (the lens says the change passes; the person says whether it should
  have). This is the only way a lens's false-pass share is measured: a finding is always a `fail`
  call, so findings alone can show only false fails;
- a requirement of a completeness verdict;
- whether a skill was followed, and a call the action judge judged.

## The model a figure is for

A figure is kept for the model that answered, as the run record says it (`modelsAnswered`,
several joined by `+`). Where the record names none, it is kept for the model the run was asked
for and the name is marked `asked:`, so that the two are never read as one. The same name is
used where a label is made and where a gate looks one up.

## Where the figures are read

The control plane reads a judge's figures to decide three things, each only for a repository that
named `HEPH_CALIBRATION_GATE`: whether a lens may block or approve alone (`Reviews.assess`),
whether a completeness verdict may close a ticket (`Evaluations.may_close?`), and whether the
action judge's verdict may stop a run. The skill judge is **measured and shown, not gated**.

The action judge's verdict ends a run inside the executor before anything is pushed, so the
control plane cannot hold it afterwards: it decides before the run starts. When it makes a
workload that is to be judged (`HEPH_ACTION_JUDGEMENT`) for a gated repository, it looks at the
labels of the `action-judge` for the model the run asks for and the Athenaeum release it reads
(the labels of a run are kept under the model that answered it, or under the asked model marked
`asked:` where none is known to have answered, and both are read), by the same rule as the other
judges: below its threshold means a sample at least the minimum with an agreement under the
minimum agreement. It then writes `judgeActionsMayStop` into the workload:

- `false` where the judge is below its threshold: the executor still judges the calls and keeps
  each verdict in the run's record, and says a call found to be a side effect in its log as
  advisory, but no call is recorded as refused and the run goes on to the push;
- `true` where the judge is calibrated, or has too few labels to be below its threshold, as the
  other judges are read: a side effect ends the run before the push, as it always has;
- nothing, for a repository that did not name the gate and for a workload that is not judged: the
  executor reads an absent field as `true`, so nothing changes until a person names the
  repository.

The decision is made when the workload is made and does not change for that run, whatever labels
are given while it runs.

## Flip rate

An input that was judged twice, by a retry, by an evaluation that was asked again, or on purpose
(below), is counted; an input judged once has no rate. The figure says how many of the inputs it
is measured on (`flip.deliberate` of the calibration API, "n on purpose" on the page) had at
least one judgement made on purpose, so that a rate read from retries is not read as one that was
measured.

### Judging the same input again on purpose

Off unless `HEPH_CALIBRATION_REPEATS` lists a repository. Once an hour (`Jobs.RepeatJudgements`,
which `ControlPlane.CalibrationRepeats.run/0` does, and which a person can run from a release with
`/app/bin/control_plane rpc "ControlPlane.CalibrationRepeats.run()"` from `fly ssh console`, not run here), for each listed repository:

1. nothing is done while an earlier repeat of the repository is still under way;
2. among the lens readings and completeness verdicts of the repository that reached a verdict and
   that a person has labelled, newest first, those with fewer than `HEPH_CALIBRATION_REPEAT_EXTRA`
   (1 to 5, default 1) repeats are asked again until each has that many, for at most
   `HEPH_CALIBRATION_REPEAT_SUBJECTS` inputs (1 to 50, default 5) in a run. The repeats count
   whatever came of them, so an input is never asked for more than the stated number of extra
   judgements in all.

A repeat is a copy of the judged workload under an id of its own: the judge is given the same
input, in the same release. It is queued and run like any other workload, so it is paid for, and
what it cost is in the spend ledger as the repository's review or judging spend. Its ticket number
is 0, which no ticket has, and its provenance names the workload it repeats. Nothing that reads a
ticket's workloads finds it; the places that read workloads of a repository leave it out (the
reviews of a pull request, the findings and requirements a person is offered to label, the
approvals offered to label, a ticket's evaluations), and ending it comments on nothing and
changes no label. Only the flip rate and the spend ledger read it. A repeat that a usage limit
stopped is not queued again; it counts as one of the repeats asked for.

The skill judge and the action judge judge inside a run's record and are not asked again: a
run cannot be repeated without repeating the work.

## At the threshold

A judge is below its threshold when its sample is at least the minimum and its agreement is
under the minimum agreement. Exactly the minimum agreement is not below it, and a sample one
short of the minimum is not measured against it.
