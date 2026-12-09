# 0056. Model judges are calibrated against a person's labels, and one below its threshold cannot act alone

## Status

Accepted

## Context

A lens decides whether a pull request is approved, a completeness evaluation decides whether a ticket is closed, and a third reading, whether a skill a run had was followed, decides what is said of the harness. Each is a model reading text. Nothing says how often any of them is right, so a change of model or of prompt moves what is blocked, approved and closed with nothing to show it, and a judge that is wrong half the time holds the same power as one that is wrong one time in twenty.

## Decision

### What a person labels

A person labels from a queue in the dashboard (`/labelling`), one thing at a time. Three kinds of thing are offered:

- a **finding** a lens raised: the judge's call is `fail` (it says something is wrong) and the person says whether that is so;
- a **requirement** of a completeness verdict: the judge's call is `pass` when it says met and `fail` when it says anything else;
- whether a **skill was followed**, as the judgement below says it: `pass` for followed, `fail` for not followed. A judgement of unknown is never offered, because it says nothing to check.

The queue offers the first thing, in an order fixed by a hash of what it is, that nobody has labelled, so it looks random and does not change between visits. A thing has one label; labelling it again replaces it. A label keeps the judge, both calls, who labelled it, when, and the model and the Athenaeum release the judge ran under, taken from the workload and its provenance as they were when it was made.

A finding a person marked wrong on the findings panel is a separate record and is not counted here: it says a finding was wrong and is never a statement that one was right, so it cannot be one of the labels of a sample that has both.

### What is measured

For each judge (a lens by its name, `completeness`, or `skill-followed`), over the labels, always with the sample size:

- agreement: the share of labels where the two calls are the same;
- false pass: the share where the judge said `pass` and the person `fail`;
- false fail: the share where the judge said `fail` and the person `pass`.

All three are shares of the whole sample. Each is reported again for each model and release, so that a change of either starts a measure of its own. The same input judged more than once is measured without a person: its flip rate is the share of such inputs that were not called the same each time. An input is a lens reading one pull request at one commit, or an evaluation of one ticket at one commit of the default branch; only a reading that reached a verdict counts.

`GET /api/calibration` serves these, and `GET /api/labels/queue` and `POST /api/labels` (a write, behind the session and the CSRF token like the others) are the queue and the label.

### Thresholds

A judge is below its threshold when its sample is at least `HEPH_CALIBRATION_MIN_SAMPLE` (default 20) and its agreement is under `HEPH_CALIBRATION_MIN_AGREEMENT` (default 0.8). With a smaller sample it is neither below nor above: the figures are shown and it is said how many labels are wanted. The defaults are chosen to be stated and are not measured; twenty labels bound agreement to within roughly plus or minus 0.18 at 0.8, which is enough to see a judge that is wrong one time in three and not one that is wrong one time in six.

### The policy, off unless a repository names it

A repository listed in `HEPH_CALIBRATION_GATE` holds a judge below its threshold to be advisory. It is measured for the model and release it is judging under, so a new release or model has no measure of its own until it has the minimum sample, and is trusted until then. Where the control plane acts on one judge alone:

- a lens that is below its threshold cannot block: its verdict is read as advisory, and its findings are not revised for. It cannot approve either: when nothing else blocks, the pull request is not approved on the code host and not merged, and the ticket says that a lens is below its calibration threshold, so that a person approves. Another lens's block still stands;
- a completeness verdict from a judge that is below its threshold does not close its ticket, however strong its evidence, and the comment says why. The ticket is left to a person.

Both are decided at one place each (`Reviews.assess` and `Evaluations.may_close?`), so that a path that acts on a judge alone cannot go around them. With the setting off, nothing here changes what is blocked, approved or closed.

### Whether a skill was followed

For a repository named in `HEPH_SKILL_JUDGEMENT` (off otherwise, and each judgement is a paid call), a run that changes code has each skill it loaded or was given judged after it ends, by one short call of the runtime for each skill, with no tools, as a failed run is diagnosed (ADR 0044). The call is given the skill's text and a summary of the run (what the agent said and each tool it called, in order, each cut to 300 characters, the last 400 kept) and answers `followed`, `not_followed` or `unknown` with a quotation of the summary. A verdict of followed or not followed whose quotation is not in the summary is kept as unknown, because nobody can check it. A skill that was only offered, a run that only reads, one the usage limit stopped, and a run that was cancelled are not judged; at most eight skills of a run are. The judgements are in the run record (`skillJudgements`), each call is a step of its own with its cost kept apart, the judgement is served beside the skill in the run's provenance, and each followed or not followed one is offered to be labelled and so calibrated by the same means.

### What this does not decide

How a person who finds a judge below its threshold improves it. The measure says that it is wrong and how, per model and release, which is what a change of prompt or model is judged against. It does not say whether twenty labels is the right size of sample or 0.8 the right line; both are settings so that a person can move them with the figures in view. The summary a skill is judged from is bounded and may not hold the moment that shows a skill was followed, which the judge is told to call unknown and which the labels are expected to show.
