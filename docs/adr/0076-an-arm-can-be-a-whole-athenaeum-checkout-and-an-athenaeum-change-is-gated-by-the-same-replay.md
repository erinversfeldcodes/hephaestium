# 0076. An arm can be a whole Athenaeum checkout, and an Athenaeum change is gated by the same replay

## Status

Accepted. Extends [0057](0057-a-release-is-gated-by-a-frozen-corpus-replayed-in-pairs-with-its-uncertainty-stated.md) and [0074](0074-a-release-generates-its-own-gate-report-from-the-latest-main-within-a-budget.md) to the repository that holds the skills and lenses.

## Context

Athenaeum ships the skills and review lenses every run is given, so a bad lens or a bad skill reaches every repository that takes the next release. Hephaestium's own release is gated by a replay of a frozen corpus (0057), and the gate is a condition of the merge (0074). Athenaeum's is not gated at all.

The replay's arms differ in one thing: the release (the executor), the model or one skill (`skill=NAME=FILE`). A change to Athenaeum may touch many skills and many lenses at once, and a lens does not reach a run through a skill file. A review entry carries the lens text in the corpus (`lens_document`), so replaying a corpus with a changed lens measures nothing: both arms read the corpus's text. And a skill is installed for the agent only when the workspace's `.athenaeum/lock.toml` names it, which the replay's fixtures never have, so the existing `skill=` key writes a file the agent is not given.

## Decision

### The arm key

`--arm NAME=athenaeum=DIR,...`: the arm's skills, lenses and lock come from the Athenaeum checkout in `DIR` and not from the corpus or the fixture. A checkout is a directory with `skills/` and `packs/`, as the repository has them. For each run of the arm:

- every `skills/<name>/` that holds a `SKILL.md` is copied, whole, to `.athenaeum/skills/<name>/` of the starting repository, and a `.athenaeum/lock.toml` naming those skills is written, which is how a managed repository gets them and how the executor installs them for the agent. What the fixture had under `.athenaeum/skills` is replaced. The fixture's `.athenaeum/manifest.toml` is kept: the manifest is the repository's, not Athenaeum's.
- for a review entry, the lens text the run is given is `DIR/packs/<lens>/review.md`, in place of the entry's `lens_document`. A checkout with no pack for a lens the corpus asks for is refused before anything runs, naming the arm and the lens: a missing lens must not quietly fall back to the corpus's text.
- the files are committed into the base of a review as well as into its head, so the diff the lens reads (`git diff origin/main...HEAD`, see `evals/README.md`) is the corpus's change and not the skills.

Nothing is written to the corpus. The copies are made in the replay's scratch directory, and a test shows the corpus directory hashes the same after a replay.

The results record the arm: `athenaeum` (the directory as given) and `athenaeum_sha256` (a hash of the checkout's `skills/` and `packs/` that the replay used, files and paths), so that a report names what was measured and a resumed suite refuses a checkout that changed.

### One thing

The arm still differs in one thing. `athenaeum` is a fourth thing an arm may vary, counted as one however many skills and lenses differ, and it is refused together with `skill=` in one arm (two ways of saying what the skills are) and, as every pair, with a second difference between two arms: `--arm a=athenaeum=OLD --arm b=athenaeum=NEW` is a comparison, `b=athenaeum=NEW,model=opus` is not. Two arms with the same directory measure run-to-run variation, as before. No existing key means anything different; an arm with no `athenaeum` key is replayed exactly as before.

### Why this is the smallest mechanism

- An overlay of the changed skill files (a `skill=` for each) needs the caller to work out what changed, cannot say a skill was deleted or renamed, has no way to carry a lens, and breaks the rule that an arm names one skill.
- A new corpus per change (a copy with the changed lens text) is a corpus frozen again with other content, which 0057 forbids, and it still would not give a run the skills.
- A key that takes a checkout is what a change to Athenaeum is: a commit of that repository. The candidate is the pull request's checkout, the current arm is the last release's checkout, and nothing in the replay needs to know which files differ. The code is a copy of the starting repository with files written into it (the mechanism `skill=` already has), one file read per review, and one hash.

### The Athenaeum gate

Athenaeum's pull requests and release are gated by the same rules as this repository's, with what differs stated:

- **Merge condition.** A `gate` job in Athenaeum's `ci.yml`, which the required `ci` check waits for, replays a pull request that would release (a `feat`, `fix`, `perf` or breaking change in its title or commits) and changes shipped content. Shipped content is `skills/`, `packs/`, `baseline/`, `contracts/`, `manifest/` and `src/`, leaving out conformance cases and the readmes of those directories; not tests, scripts, workflows or documents. The shipped digest is a hash of the modes, blobs and paths of those files at a commit, so a squash or a rebase merge does not change it.
- **The arms.** Candidate: `athenaeum=` the pull request's checkout. Current: `athenaeum=` a checkout of the latest Athenaeum release tag. Both are run by the published heph release (installed with `scripts/install-release.sh latest`, which checks `SHA256SUMS`) and its executor, so the executor is not what differs.
- **The corpora.** `evals/integrity-v2`, `evals/lenses-v2` and `evals/synthetic` of Hephaestium, taken by checking Hephaestium out at a commit recorded in Athenaeum's workflow, never copied, with that commit's `evals/thresholds.toml`. Each is replayed and gated alone, because a results file is of one corpus; the report Athenaeum stores holds the three, passes only if all do, and records each corpus's frozen hash and the thresholds' hash.
- **Budget and credential.** The same flags and variables (`--budget-usd`, `--run-budget-usd`, `HEPH_GATE_BUDGET_USD`, `HEPH_GATE_RUN_BUDGET_USD`; the default of the run's cap is 1.00 and of the whole gate 12, since the three corpora are 122 runs where Hephaestium's one is 78), the same secret name `HEPH_GATE_AGENT_TOKEN` in an environment named `release-gate` of the Athenaeum repository, read by the replay step alone and passed on only with `--agent-env`. The budget is for the whole gate: each corpus gets what the earlier ones left.
- **Store and release.** A pass is stored on the `gate-reports` branch of Athenaeum by shipped digest, by Hephaestium's `scripts/store-gate-report.sh` from the pinned checkout. The release workflow asks for an override, then a stored report for its content, and only then replays, with the same tip-of-main rule, and its publish job checks the report before the tag.
- **Copy or reuse.** The corpora, the thresholds, the installer and the store script are reused from the pinned checkout. The decision and check script (`scripts/gate.sh`) is Athenaeum's own, adapted from Hephaestium's `scripts/release.sh`, because its rule for shipped content, its overrides directory, its thresholds and frozen files (in another repository) and its three-corpus report all differ; parametrising Hephaestium's script for another repository's layout would put that repository's paths in this one. Athenaeum's check script and its test say what each of them refuses.

### What the first report needs

The first report is made by the first gated Athenaeum pull request, a paid replay bounded by the budget variables. The cost is not measured for this gate: the three corpora are 122 runs at one repeat (22 + 26 + 74), and earlier replays of them spent between $0.06 and $0.08 a run, so about $8 to $10, which is why the default budget is 12 and not 8.

## Consequences

- A change to a lens or a skill is measured before it merges, by what agents then do with it, and a change shown worse by its whole interval does not release.
- The delivery rate of Athenaeum's gate is read from `synthetic`, the lens figures from all three, and the integrity figures from a corpus named `integrity` only (see `evals/thresholds.toml`): `integrity-v2` is judged on lens precision and recall until its thresholds are set.
- Athenaeum's workflow names a Hephaestium commit and installs the latest heph release, so a Hephaestium change that alters the corpora or the thresholds reaches Athenaeum when someone moves that one pinned commit.
- The existing `skill=` key keeps its meaning. It remains a way to measure one skill file in a fixture that already names it in its lock.
