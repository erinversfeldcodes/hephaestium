# 0057. A release is gated by a frozen corpus replayed in pairs, with its uncertainty stated

## Status

Accepted. Superseded in part by [0074](0074-a-release-generates-its-own-gate-report-from-the-latest-main-within-a-budget.md): the release workflow makes the gate report itself, and a person no longer runs the replay and commits it. The rest stands.

## Context

A change to a skill, a prompt, the executor or the model ships on unit tests alone. Nothing shows whether agents got better or worse at the work, what they cost or how long they took, and each of the three moves with no one told. The runs are not deterministic, so one run of each side proves nothing, and a single number with no interval invites a conclusion the data does not hold.

The evidence that would show it is a set of tickets run the same way through two versions of the harness. Two things spoil such a set before the first run: choosing the tickets after seeing how a change did, and counting repeats of one ticket as if they were different tickets.

## Decision

### The corpus

A replay corpus is a directory of `corpus.toml`, written in TOML (the format is in `evals/README.md`). Each entry is a ticket (title and text), the repository, the state it started in, how it is known to end, and the tests that proved it.

The starting state is a directory of files beside the corpus, or a commit of a repository. Two kinds of corpus are kept:

- A **synthetic** one: planted tickets over a small fixture repository, and review entries whose files carry defects planted at known lines. It is cheap to replay, and because the answer is known it is what lens precision and recall are counted against.
- A **history** one, cut from this repository's own merged changes by `heph eval corpus build`: a change that has 2 to 25 changed files and at most 1,500 changed lines and adds or changes a test; the base is the change's first parent and the reference is its diff against it. A change with no ticket that can be found is left out. The ticket is the issue its pull request closed, else the one it referred to, and it is read from GitHub, not taken from the commit message, which describes the answer.

An entry is **verified** only when `heph eval corpus verify` ran its tests at the base, with the tests of the change put there, and at the reference, and saw them fail and then pass. It says whether the failure was a failed test or a build that did not finish. An entry whose tests need Postgres or a browser is not run and stays unverified; an unverified entry may be replayed, and the report does not hide that it is one.

### Freezing

`heph eval corpus freeze` writes `frozen.toml`: a SHA-256 of each entry (its fields and the bytes of the files it names) and of the whole, with the date. A replay holds the corpus to it and refuses a corpus that has changed, names the entries that did, and refuses one never frozen. A frozen corpus cannot be frozen again with other content: a changed corpus is a new corpus under a new name.

The reason is the rule that the corpus is chosen before the harness it measures changes. A corpus that can be adjusted afterwards can be adjusted until the change looks good.

### Arms and repeats

An arm varies one of: the release (the executor binary, with a label for its tag), the model, or one skill (its text is put into the repository the entry starts from as a commit of its own). Arms in one comparison differ in one thing, so that a difference has one cause; two arms that differ in nothing are allowed, and measure how much a run varies on its own. Each entry is run through each arm `--repeat` times, and the arm that goes first is rotated so none is always first.

A replay delivers nothing: it runs the executor without delivery in a directory of its own. It reads the outcome, the cost and the duration from the run record, and a lens's findings from the verdict in it. A cost is the USD total the runtime reported, else the one Hephaestium estimated, and never a sum across sources; a run that gives none is left out of the cost figure and charged its whole cap against the budget.

### The suite's own spend is bounded

`--budget-usd` bounds the suite. Each run is given a cap (`--run-budget-usd`), and the suite stops before a run if what it has spent plus that cap would pass the budget. It says so, with what was spent and how many runs were done of how many planned, and the results say the same. A suite that stopped is incomplete and the gate fails it. The bound holds as far as the executor holds a run to its cap.

### Pairing and uncertainty

The entry is the unit. For each arm an entry gives a numerator and a denominator (delivered over runs, dollars over runs, true findings over findings), and the figure for a set of entries is the sum of the numerators over the sum of the denominators. A difference is taken over the entries both arms ran. Its interval is a percentile bootstrap that resamples whole entries, so that the repeats of an entry, which are alike, are not counted as more evidence than there is. The interval is 95%, from 10,000 resamples with a fixed seed, so the same results always give the same report.

Below a stated number of paired entries (five unless the thresholds say otherwise) the report says it is **not enough** and gives no difference, however it came out. The figure for each arm is still shown.

### The gate

`heph eval gate` takes a candidate and the current release from one results file, and thresholds a person wrote in `evals/thresholds.toml`: how far delivery rate, lens precision and recall may fall, and how far cost and duration may rise as a share of the current release's. A figure fails only when the whole interval lies beyond its threshold: the candidate is shown worse. A difference the interval cannot tell from no change passes, and the gate says it is not shown worse and why. A figure with a threshold and too few entries, or no data, fails, because a release is not made on nothing. A suite that is incomplete, or that spent more than the thresholds let it, fails. It exits 0, 1 or 3 as a gate run, and writes a report that names the candidate's commit, the hash of the frozen file and the hash of the thresholds it was made under.

Lens precision and recall are counted from the blocking findings a lens reports on a review entry against the defects planted in it: a finding is true when its evidence names a planted file and, where the defect is on a line, a line within two of it. Precision is the share of blocking findings that are true and recall the share of planted defects that a blocking finding names. A finding on an entry with nothing planted is false.

### A release that did not pass is not tagged

The release workflow has a job that runs `scripts/release.sh gate-check`, and the job that creates the tag needs it. The check passes when `evals/gate-report.json` says the gate passed, names a commit that is an ancestor of the one being released, and nothing outside `evals/`, `docs/` and the root documents changed after it, and the report was made under the thresholds and the frozen corpus in the repository now. Otherwise it passes only when a file `evals/overrides/<tag>.toml` names a person (a GitHub login), a reason of at least ten characters and a date. An override that lacks any is refused even where a report passed, so a half-written one is never quietly ignored. The release notes record how the gate was passed or who overrode it and why.

The report and the override are files in the repository, so each arrives by pull request, and an override is a person's act on the record, not a setting.

### What this does not decide

Whether the thresholds are the right ones. They are chosen to be stated, not measured, and are set before the first replay. A paid replay is not run by any check in this repository: the report that lets a release through is made by a person running the suite, so the number of paid runs is a person's choice. The synthetic corpus measures the harness on a small Python library and its planted defects, and says little about other stacks. The history corpus is cut from public tickets of this repository, but a run that reads a pull request's own discussion is not replayed here. That a run's tests, put onto the delivered change, pass is not checked by the replay; delivery is the run's outcome.

## Consequences

- Every release now needs a gate report or an override committed before it is made. Until one exists the release job fails and nothing is tagged.
- A change to a corpus entry, a threshold or the corpus's name is visible in the report that a release rests on, because the report holds their hashes.
- The suite costs real money when it is run with a real agent, and the report says how much, and that it was bounded.
