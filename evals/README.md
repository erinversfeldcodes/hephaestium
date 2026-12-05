# Evaluating the harness

A replay corpus is a frozen set of tickets, each with the state it started in. A replay runs
each through two versions of the harness (two arms) and a report says, entry by entry, how they
differ in what they delivered, what they cost and how long they took, with the uncertainty
stated. A gate holds a release to that. The decisions and their reasons are in
`docs/adr/0057-*.md`.

Nothing here runs a paid agent unless you start a replay with one. The replay of the tests in
this repository uses stand-in executors, and the checks of the arithmetic use numbers a test
chose; each says so.

## The commands

```
heph eval corpus build --repo PATH --before YYYY-MM-DD --repository OWNER/NAME --out DIR
                       [--rev REV] [--name NAME] [--source URL_OR_PATH] [--tickets gh|none] [--limit N]
heph eval corpus verify DIR --repo PATH [--scratch DIR] [--id ID]... [--timeout-seconds N]
heph eval corpus freeze DIR [--on YYYY-MM-DD]
heph eval corpus check DIR
heph eval replay --corpus DIR --arm NAME=KEY=VALUE,KEY=VALUE ... --budget-usd X --out DIR
                 [--repeat N] [--run-budget-usd X] [--model NAME] [--only ID]...
                 [--agent-command JSON] [--agent-env NAME]...
heph eval report --results FILE [--baseline ARM] [--min-entries N] [--json FILE]
heph eval gate --results FILE --candidate ARM --current ARM --thresholds FILE
               [--report-out FILE] [--candidate-commit SHA]
```

The order is: build (or write) a corpus, verify it, freeze it, replay, report, gate. A corpus is
frozen before the harness it measures changes, and verifying changes it, so verify first.

## The corpus format

`corpus.toml`:

```toml
schema_version = 0
name = "synthetic"

[[entry]]
id = "s-001"                  # letters, digits, - and _
kind = "implement"            # or "review": one lens reads the starting files
title = "Slugify a title"
body = "The ticket's text."
repository = "acme/widgets"   # OWNER/NAME, as the workload names it
base_files = "fixtures/widgets"   # a directory beside the corpus: the starting files
# or, for a real history:
# source = "https://github.com/OWNER/NAME.git"   # or a path beside the corpus
# base_commit = "40 hex digits"
reference_commit = "40 hex digits"   # the commit that satisfied the ticket, if there is one
ticket_url = "https://github.com/OWNER/NAME/issues/N"
expected_outcome = "completed"       # how it is known to end; "blocked" for a ticket that must ask
tests = ["path/to/test"]             # the test files the change added or changed
test_command = ["cargo", "test", "-q", "-p", "heph", "--test", "run"]
test_workdir = "dashboard"           # where the command runs, if not the root
needs = ["postgres"]                 # what a sandbox lacks: verify does not run such an entry
verified = false                     # set by `corpus verify`, never by hand
verified_note = "..."

lens = "python"                      # a review entry: the lens
lens_document = "lens/python.md"     # its text, a file beside the corpus

[[entry.planted]]                    # a defect planted in the starting files of a review
file = "src/pay.py"
line = 6
note = "money is held as a float"
```

Exactly one of `base_files` and `source` with `base_commit` names where an entry starts. Files
are made into a one-commit repository with fixed names and dates when a replay needs one, so the
same files are always the same commit.

### Freezing

`freeze` writes `frozen.toml` beside the corpus: the SHA-256 of each entry (its fields and the
bytes of the files it names) and of the whole, and the date. `replay` refuses a corpus that has
changed since, and names the entries; `check` does the same alone. A frozen corpus is never
frozen again with other content: copy it to a new name.

### Verifying

An entry is `verified = true` only after `heph eval corpus verify` put the entry's `tests` onto
its base commit and ran `test_command` there and saw it fail, then ran it at the reference and
saw it pass. The note says whether the failure was a failed test or a build that did not finish.
Where it did not run, or did not see that, `verified` stays false, and the note or the output says
why.

## Arms

`--arm NAME=KEY=VALUE,...` with these keys, each optional:

- `executor=PATH`: the executor binary, which is the release. `release=TAG` labels it.
- `model=NAME`: the model the workload asks for.
- `skill=NAME=FILE`: replace the skill `.athenaeum/skills/NAME/SKILL.md` with the file's text.

Arms in one comparison differ in one thing. Two that differ in nothing measure the run-to-run
variation. Every run goes in its own directory under `--out`, without delivery.

`--budget-usd` bounds the suite. Each run is held to `--run-budget-usd` (1.00), and the suite
stops before a run if what it has spent plus that cap would pass the budget; the results and the
output say it stopped. A real replay passes `--agent-command` only for development: leave it out
and the executor runs the agent it is configured with.

## Reading a report

The report pairs the two arms by entry and gives, for each figure, the figure of each arm, the
change, and its 95% interval (a bootstrap over entries, 10,000 resamples, a fixed seed). Below
`--min-entries` paired entries (5) it says "not enough" and gives no change.

- delivery rate: the share of runs of entries expected to complete that completed.
- lens precision, recall: counted for review entries against their planted defects. A blocking
  finding is true when its evidence names a planted file and, where the defect has a line, a
  line within two of it as `file:LINE`.
- cost: the USD total of the run record, per run. A run with none is left out and charged its cap
  against the budget.
- duration: from the run record's start and end, per run.

## The gate and the release

`evals/thresholds.toml` holds what a candidate has to show. `heph eval gate --report-out
evals/gate-report.json` writes the report a release rests on. A figure fails only when the whole
interval is beyond its threshold; a difference the interval cannot tell from none is "not shown
worse" and passes, and says so. Too few entries, no data for a figure that has a threshold, an
incomplete suite or one that overspent all fail.

A release is tagged only when `scripts/release.sh gate-check` passes, which wants one of:

- `evals/gate-report.json` with `passed` true, made for a commit the release descends from with
  nothing but `evals/`, `docs/` and root documents changed since, under the thresholds and the
  frozen corpus in the repository now; or
- `evals/overrides/<tag>.toml`, a person's record that they released without the gate:

```toml
person = "a-github-login"
reason = "at least ten characters saying why"
date = "2026-12-05"
```

An override with no person, no reason or no date is refused. The release notes say how the gate
was passed, or who overrode it and why.

## The corpora here

- `evals/synthetic`: seven planted tickets over a small Python library (one that is meant to end
  blocked) and six review entries, five with defects planted at known lines and one clean. Frozen.
  The tests of the planted tickets are not part of it, so nothing in it is "verified" in the sense
  above: its answers are planted, not taken from a history.
- `evals/pre-epic`: 172 changes cut from this repository's own history, before 2026-11-27, each
  with the public ticket its pull request closed or referred to. Frozen on 2026-12-05. Thirty
  are `verified = true`: their Rust tests were run at the base and at the reference in a scratch
  checkout and seen to fail on a test and then pass. The rest are not: 22 Rust entries whose
  tests fail at the base only because they do not build there (a new test of a new function) or
  have nothing to run, and the entries whose tests need Postgres or a browser, or run under
  vitest, which were not run. The replay of a corpus this size is a choice of `--only` entries,
  since each run of a real agent costs money.
