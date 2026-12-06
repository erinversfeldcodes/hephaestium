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

Only two judges are read by the control plane to decide anything: the lenses (`Reviews.assess`)
and the completeness judge (`Evaluations.may_close?`), and only for a repository that named
`HEPH_CALIBRATION_GATE`. The skill judge and the action judge are **measured and shown, not
gated**. The action judge's verdict ends a run inside the executor before anything is pushed;
the control plane never sees that decision to hold, so a poor agreement is a figure on the
calibration page and not a switch. Making the executor trust the action judge less when its
agreement is low is a decision for its own record, because it changes what stops a run.

## Flip rate

An input that was judged twice, by a retry or by an evaluation that was asked again, is counted;
an input judged once has no rate. **There is no deliberate repeat**: nothing asks a lens or the
completeness judge to read the same input again in order to measure it, so the flip rate covers
only the repeats that happened for another reason, and a judge nobody retried shows none.

## At the threshold

A judge is below its threshold when its sample is at least the minimum and its agreement is
under the minimum agreement. Exactly the minimum agreement is not below it, and a sample one
short of the minimum is not measured against it.
