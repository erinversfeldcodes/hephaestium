# Release

A merge to main that ships (a `feat`, `fix` or `perf` commit since the last tag) is released by
`.github/workflows/release.yml` with no person in the loop, once CI has passed on it. The decision
is [ADR 0074](../adr/0074-a-release-generates-its-own-gate-report-from-the-latest-main-within-a-budget.md);
what the gate measures is in [`evals/README.md`](../../evals/README.md).

## The gate at the pull request

The gate is first a condition of the merge. The `gate` job of `ci.yml` is one of the jobs the `ci`
check waits for, and `ci` is the check main's ruleset requires, so a pull request cannot merge while
its gate is red. It runs only after the cheaper jobs (docs, commits, rust, and the rest `ci` waits
for) have passed, only for a pull request that is not a draft, and a newer push to the pull request
cancels a gate still running for the old one.

**When it spends.** It does nothing, and is green at no cost, unless all of these hold:

- the pull request would release. Its title is read as the message a squash merge makes, and each
  of its commits as what a rebase merge keeps: a `feat`, a `fix`, a `perf`, or a breaking change
  (`type!:` or a `BREAKING CHANGE:` footer) in either makes it one. `docs`, `test`, `chore`, `ci`,
  `refactor`, `build` and `style` do not. The title is linted by the pull request text check, as
  before. An edit to the title starts no new run of `ci`, so a title changed afterwards from `docs`
  to `fix` is not gated at the pull request; the release's own gate catches it (below).
- it changes what a release ships: the digest of the shipped content at its head
  (`scripts/release.sh shipped-digest`, which leaves out `evals/`, `docs/` and top-level markdown
  files) differs from the base's;
- no passing report is stored for that digest.

A pull request that passes one of these tests passes the gate with a line in the job log saying why.

**What a contributor sees.** A releasing pull request that changes shipped code shows `gate` running
for up to about an hour, then green, and the passing report is stored. When it is red, open the job
summary: the gate's lines name the figure that failed and why, and the run's `gate-evidence` artifact
holds `report.txt`, `results.json` and `gate-report.json`. Fix the change, or, if the change should
not release, retitle it to a type that does not and push (a title edit alone does not re-run it; an
empty commit does not either, since the digest is unchanged: push the change). A pull request from a
fork, or from Dependabot, has no credential: if it would release and changes shipped code, the job fails
saying so, and a person with write access pushes the change to a branch of this repository. Dependabot's
`build(deps)` and `chore(deps)` titles do not release and pass.

**The store.** A pass is written to the `gate-reports` branch, which holds only
`reports/<shipped_digest>.json` and `reports/<shipped_digest>.results.json`. A squash or rebase merge
(the only kinds the ruleset allows, with the branch required to be up to date) lands the same shipped
content as the pull request's head, so the digest is the same and the release made from the merge finds
the report: `scripts/release.sh stored-report <digest>` prints it and refuses one that failed, measured
other content, or was made under other thresholds or another corpus. The release then spends nothing.
Create nothing on that branch by hand; if a report is wrong, delete its two files by a push to the
branch, and the next gate runs again. The job that writes it has `contents: write`; main stays protected.

**The environment must allow pull request branches.** The `release-gate` environment must not require
reviewers and must not limit deployment branches to main: a pull request's job runs on
`refs/pull/<n>/merge`. Leave "Deployment branches" at all branches, or add that pattern.

**Exposure.** The replay runs the pull request's own code with the credential. A pull request from
this repository runs its own `ci.yml`, so any person with write access can already read what the job is
given, and so could a misused one spend up to the provider's limit, or store a report the gate did not
measure. The provider-side spend limit is what bounds it, and write access is what limits who. Forks and
Dependabot get no secrets and cannot take part.

**Cost.** About $5 for each push to a releasing pull request that changes shipped code and has no stored
report, at most the budget (default $8); nothing for a push that changes nothing shipped, or that matches
a stored report. A day of n such pushes costs up to n replays: a newer push cancels the run for the old
one, which wastes what that run had spent. Size the provider's monthly limit for the busiest weeks, not
for the releases.

**Dry run.** Open a small pull request titled `fix: ...` that changes a line of shipped code. Set the
repository variables `HEPH_GATE_BUDGET_USD` to `0.30` and `HEPH_GATE_RUN_BUDGET_USD` to `0.10` first.
Expected: `gate` builds, installs the previous release and the CLI, starts the replay, stops on its
budget and fails the gate as incomplete; the pull request cannot merge; `gate-evidence` is attached to
the run; nothing is stored. Restore the variables, push again, and the next gate is the real one.

## What the workflow does

1. `plan` works out the version from the commits since the last tag. No releasable commit, no
   release.
2. `answer` checks whether the gate is already answered: an override for the tag
   (`evals/overrides/<tag>.toml`, held to its rules), or the report the pull request's gate stored
   for the digest of the content to release (the usual case), or a committed
   `evals/gate-report.json` with that `shipped_digest`. If so, nothing is spent.
3. Otherwise, for a commit that reached main with no stored report (a change pushed past the rules,
   or content that changed since the pull request passed), `gate` is the backstop. It builds the
   candidate from the commit, takes the previous tag's binaries
   (`scripts/install-release.sh`, checked against `SHA256SUMS`), installs the pinned Claude Code CLI,
   replays `evals/synthetic` through both three times each, reports, and gates against
   `evals/thresholds.toml`. Its lines are in the job summary. It always keeps `gate-report.json`,
   `results.json`, `report.txt` and `gate.txt` as the workflow artifact `gate-evidence` (30 days).
4. `publish` checks the report with `release.sh gate-check --report`, creates the tag and the release,
   and attaches `gate-report.json` and `gate-results.json`. The notes carry the gate's section.

5. `worker-images` (its own workflow, started when this one finishes, so a failed image build
   cannot undo the release) publishes the worker images: see
   [The worker images](#the-worker-images).

## The worker images

`.github/workflows/worker-images.yml` builds `heph-worker` and `heph-worker-gazebolang` for
linux/amd64 and linux/arm64 for the release's version (on the matching runners, with
`--hook-from release`), runs `scripts/test-worker-image.sh` against each before anything is pushed,
and then pushes `ghcr.io/erinversfeldcodes/heph-worker:<version>` and
`ghcr.io/erinversfeldcodes/heph-worker-gazebolang:<version>` and appends their digests to the
release notes under "Worker images". Nothing is built locally: a worker starts with
`heph worker --container ghcr.io/erinversfeldcodes/heph-worker-gazebolang:<version>`
([the worker image](../worker-image.md)). `scripts/build-worker-image.sh` stays for building a
candidate.

- **It does not block the release.** A failing check or build fails only this workflow; the release
  stays. Fix the cause and run it again: Actions, worker-images, Run workflow, `version` set to
  the release's version without the `v`. A run by hand replaces the notes' section.
- **Why it follows the release run.** `release.yml` makes the release with the default token, and
  an event made with that token starts no other workflow, so the `release: published` event would
  never fire. The workflow starts when `release` completes and takes the latest release, stopping
  when the notes already hold the section.
- **The first publication.** A package is private when first created. Once, after the first run, a
  person makes each package public: on GitHub, the owner's Packages, `heph-worker`, Package
  settings, Change visibility, Public, and the same for `heph-worker-gazebolang`. Later versions
  keep it.
- **First run, before relying on the trigger.** The workflow could not be run where it was written.
  A person runs it by hand for the existing release: Actions, worker-images, Run workflow, on main,
  `version` `0.127.1`. Expect both build legs to pass their tests, the push job to push
  `0.127.1`, and the release notes of v0.127.1 to gain the digests.

## The credential

- **What:** the secret `HEPH_GATE_AGENT_TOKEN` in the GitHub environment `release-gate`
  (Settings, Environments). It is a Claude Code OAuth token (the one `claude setup-token` prints) or
  another credential the Claude Code CLI reads as `CLAUDE_CODE_OAUTH_TOKEN`. Only the `gate` jobs
  (the pull request's in `ci.yml` and the backstop's in `release.yml`) are in that environment, and
  only the replay step of the shared `gate-replay` action reads the secret; the replay gives it to the
  agent process alone. The workflow never prints it. The environment must allow pull request branches
  (see above), and the credential is exposed to the code of every pull request from this repository.
- **Spend limit at the provider:** set one on the account the token belongs to, before the first run.
  The workflow bounds a run at the repository variables below, but that bound is the executor's, and
  the provider's limit is the one that holds if the executor does not. Use an account of its own for
  the gate so its spend is its own, with a monthly limit of at least ten replays at the budget (the
  default budget is $8, so $80), which is what a busy week of merges costs.
- **Rotate it:** make a new token on the provider's side, replace the secret in the `release-gate`
  environment, then revoke the old token. Do it on a schedule you can keep (every 90 days), at once
  when it may have been exposed, and when the person who made it leaves. The next gate run reads the
  new value; nothing else changes.
- **If it is missing or revoked:** the replay step fails at once saying the secret is not set, or the
  agent fails to authenticate and the suite is incomplete. Either fails the gate and releases nothing.

## The budgets

The repository variables `HEPH_GATE_BUDGET_USD` (the whole replay, default 8) and
`HEPH_GATE_RUN_BUDGET_USD` (one run, default 1.00) are read by the `gate` job; a manual run can name
smaller ones. The thresholds' `max_suite_spend_usd` (25) is a further ceiling the gate checks. A
suite that stopped on its budget is incomplete and fails the gate: it is never a pass, so a budget
set too low releases nothing. The last full replay of this corpus (78 runs) spent about $5.

## Cost and frequency

One replay costs about $5 at the default budgets and never more than the budget. Most are spent at
the pull request (see above); the release's own backstop spends only for a commit with no stored
report. At release time only the latest main is gated: the workflow's concurrency group runs one
release at a time and keeps at most one waiting, so a newer run replaces an older waiting one, and a
running one is never cancelled. A day of n merges therefore costs at most one backstop replay while
another is running plus the one waiting, not n.
The version is derived from every commit since the last tag, so the run for the newest main releases
the commits whose runs were replaced. A run whose commit is no longer the tip of main stops before
the replay (and again before the tag), saying which commit is the tip.

## The first run: a dry run, by a person

The workflow could not be run where it was written, because it needs the secret and is paid. Before
relying on it, a person:

1. creates the `release-gate` environment, adds the secret, and sets the provider's spend limit;
2. runs the workflow by hand (Actions, release, Run workflow, on main) with `budget_usd` of `0.30` and
   `run_budget_usd` of `0.10`;
3. expects the `gate` job to build, install the previous release and the CLI, start the replay, stop
   on its budget and fail the gate as incomplete, with nothing published and `gate-evidence`
   attached to the run. That proves the secret, the CLI, the installer, the artifacts and the summary
   without a release. Only then is a run with the default budgets worth its cost.

## When the gate fails

Nothing is published. Open the run's summary: the gate's lines say which figure failed and why
(a delivery rate or a lens figure worse than the threshold with its interval, too few entries, an
incomplete suite, a suite that spent more than the thresholds allow). Download `gate-evidence` for
`report.txt` (the figures with their intervals) and `results.json`.

- A candidate shown worse is a defect in the change: fix it, and the next merge is gated again.
- An incomplete suite means the budget was too low for the corpus or the agent could not run: read
  the results before raising `HEPH_GATE_BUDGET_USD`.
- A failure of the workflow itself (the install, the CLI, the credential) is fixed and the run is
  re-run from Actions; the suite resumes from nothing, so a re-run spends again.

## The override

A person who must release without the gate commits `evals/overrides/<tag>.toml` with their GitHub
login, a reason of at least ten characters and the date. It is checked as before, it names who made
it, the `answer` job accepts it so no replay runs, and the release notes record it. The tag is the one
the failed run was going to make (the job's name says it).

## A release that is refused for another reason

- `is not the tip of main`: a newer commit exists. The run for it makes the release; nothing to do.
- `no earlier release to compare`: there is no tag to take the current release from. The first release
  needs an override.

## The Athenaeum release

The release of Athenaeum is gated by the same replay with arms that are Athenaeum checkouts
([ADR 0076](../adr/0076-an-arm-can-be-a-whole-athenaeum-checkout-and-an-athenaeum-change-is-gated-by-the-same-replay.md)).
Its workflows and its runbook (`RELEASING.md`) live in the Athenaeum repository, with its own
`release-gate` environment and its own `HEPH_GATE_AGENT_TOKEN`. What this repository owes it: the
corpora `evals/lenses-v2`, `evals/synthetic` and `evals/integrity-v2` and `evals/thresholds.toml` stay
as they are at the commit Athenaeum pins (a change to them is a copy under a new name, and Athenaeum
moves its pin by a pull request); `scripts/install-release.sh` and `scripts/store-gate-report.sh` keep
their interfaces; and a release of heph that has the `athenaeum=` arm exists before Athenaeum's first
gated pull request, since the gate installs the latest release and fails before spending when it does
not know the arm.
