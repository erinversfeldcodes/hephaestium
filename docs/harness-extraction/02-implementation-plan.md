# Harness extraction, step 2: implementation plan

How the agent harness in `~/thestacks` becomes a reusable harness in
`~/athenaeum`, enforced by a runtime in `~/hephaestium`, and is then removed
from `thestacks`.

Written 2026-11-16. It follows `01-classification.md` and replaces that
document's guesses with a full read.

## What was read

- Read in full by me: `orchestrator-agent.md`, `staff-engineer-agent.md`,
  `principle-engineer-agent.md`, `standards/completion-bar.md`, the generic
  reviewer and researcher, `AGENTS.md`, and all 14 skills.
- Read in full by two delegated readers, whose reports I am relying on: the 10
  specialists, 9 reviewers, the other 6 standards and `exemplars.md`; and the
  MCP server, hooks, harness scripts, decision records, issue template and
  sample state files.
- Nothing was executed. Every claim about what a script does comes from
  reading it. Claims marked "likely" below were not confirmed by a run.

## What the full read established

### 1. The harness has already written the runtime's requirements

Its own text records each time a rule enforced only by a prompt was skipped.
Each is a mechanism the runtime can own.

| Recorded failure | Where it is recorded | Mechanism that removes it |
|---|---|---|
| 42 of 43 campaign issues had a staff review and 1 named any stack reviewer | `staff-execute`, `staff-review`, `completion-audit` | The runtime computes the touched stacks from the diff and refuses "done" without a recorded verdict per required lens |
| Waves reported complete when they were not, twice | `staff-engineer-agent.md` Stage 6 | Completion is a query over run records, never a statement by an agent |
| A campaign paused five times for status | `staff-campaign` autonomy contract | Unattended runs have no one to ask; progress is the run record |
| Feedback logs designed and never written: 10 files, 0 entries | `docs/agents/feedback/` | A diagnosis is recorded automatically for every failed run and every `NEEDS_REVISION` |
| Phantom `#NNN` references and unbacked DoD boxes | `completion-bar.md` items 9 and 10 | Tickets are GitHub issues, so a number either resolves or does not; evidence is a link to a run or check, not a regex match |
| Mutation probes colliding in one working tree and a shared scratchpad | `staff-engineer-agent.md` parallelism constraints | Each run has its own workspace and run directory |
| Worktrees lose the gitignored `notes/` | same | Goal documents are committed to the repository, so every workspace has them; the runtime mounts nothing |
| "Do not modify the tests" is an instruction to the implementer | `orchestrator-agent.md` 2A-iii | Tests are written by one run and mounted read-only into the next |
| Failing-test evidence is pasted output that the orchestrator reads | 2A-ii, reviewer Axis 0 | The runtime runs the new tests itself and requires assertion failures before it starts the implementation run |

### 2. Some enforcement that the documents call mechanical is not running

- **The issue-evidence hook is inert.** `issues/` and `plans/` were gitignored
  on 2026-08-11. `check-issue-evidence.sh` finds files through git, so it now
  sees nothing. `AGENTS.md`, the completion bar and the orchestrator still
  describe it as mechanical enforcement.
- **The per-issue state machinery is already unused.** Per-issue state files
  stop at about issue 260 and epic state files at 317, while issues run to
  567. The live state is one campaign file of 282 KB that agents edit by hand.
- **`wave-status.sh` likely crashes** on any campaign item citing epic 317,
  because one child is recorded as a string where the script expects an
  object. Its `--next` mode exits before printing violations.
- **Hooks skip silently when a tool is missing**, and `sobelow` runs without
  `--exit`, so a finding may not fail the hook.
- **The evidence check is weak.** Any backtick span, date or `#N` counts as an
  evidence token.

### 3. Facts are stated in several places and have drifted apart

- Whether generated code is committed is stated four different ways across
  the Elm agent, the code-quality standard and the protobuf agent. The
  repository ignores all four generated directories.
- The reviewers' Axis 0 looks for "Failing Test Evidence (item 5)". No
  specialist's report format has that item; it exists only in the orchestrator.
- "Maximum 2 revision cycles" appears only in the orchestrator, not in any
  specialist or reviewer that is bound by it.
- At least 14 cited paths do not exist, including
  `plans/consolidated-roadmap.md`, which all seven stack reviewers are told to
  read.
- The database roles are listed in four files and the rate-limit table in two.
- "12 layers" in `standards/testing.md` and "13 layers" in the completion bar
  are two different lists with nearly the same name.

The plan's answer is one home per fact: product facts in the repository's
manifest or its own docs, stack facts in a pack, process facts in one skill.

### 4. The execution-model decision rests on one trial

The hybrid orchestrator was chosen from a single test issue, with no reviewers
run in two of the three arms and no cost recorded. Athenaeum should carry that
record as history, not as a settled result. Re-deciding it is a job for the
replay harness in phase 6.

## Target shape

Three parts with one rule between them: athenaeum is content, hephaestium is
code, and a repository describes itself in a manifest.

### Athenaeum (content)

```
athenaeum/
  skills/        one directory per generic skill, each a SKILL.md
  contracts/     specialist report, reviewer verdict, finding and gate-result schemas
  packs/
    elixir/  elm/  rust/  python/  postgres/  protobuf/  platform/
    privacy/  ai-safety/  taste/
  manifest/      the manifest schema and a worked example
  docs/adr/      decisions, including the three-model trial as history
```

- A pack holds what is true for any repository on that stack: the specialist
  and reviewer content for it, its standards, and its lint and test command
  defaults.
- Consumers pin a revision in a lock file and receive updates as a sync pull
  request. Forge's `.agents/skills.lock` and `sync-skills.yml` are the model.
- Athenaeum's own CI checks that every path and skill a file cites exists.
  That one check would have caught the 14 dead references.

### The manifest (one per consuming repository)

A sketch, to be settled in phase 1. Names are placeholders.

```toml
[toolchain]
wrapper = "nix develop --command"
inside_env = "STACKS_DEV_SHELL"

[[component]]
name = "core"
pack = "elixir"
root = "apps/core"
paths = ["apps/core/**"]
generated = ["apps/core/lib/stacks/gen/**"]
test = "mix test"
lint = ["mix format --check-formatted", "mix credo --strict", "mix sobelow --exit"]
lenses = ["elixir", "contract"]

[gates.regression]
run = "just ci"
[gates.fresh_db]
when_paths = ["apps/core/priv/repo/migrations/**", "dbt/models/**"]
run = "just fresh-db-verify"
[gates.preview_e2e]
when_paths = ["apps/**", "frontend/**", "deploy/**"]
run = "scripts/deploy-preview.sh"
result = "json"

[workspace]
bootstrap = "just bootstrap-worktree"
secrets = ["FLY_API_TOKEN", "NEON_STAGING_URL"]
mount_readonly = ["notes/"]

[docs]
architecture = "docs/technical-architecture.md"
stories = ["docs/user-stories.md", "docs/user_stories/"]
mapping = "docs/implementation-mapping.md"
goals = ["notes/product-ideas.md", "notes/phase-portfolio-plan.md"]
decisions = "docs/decisions/"

[drive]
preview = "scripts/deploy-preview.sh"
auth_recipe = "docs/runbooks/drive-auth.md"
running_code_paths = ["apps/**", "frontend/**"]

[review]
blocking = ["stack", "contract", "privacy", "system", "test-truth"]
advisory = ["design", "ux"]
max_revision_cycles = 2
```

Two requirements come straight from the findings:

- A gate reports a structured result. Today `run_e2e_gate` greps the deploy
  script's output for `PASS deploy:` lines.
- A missing tool fails the gate unless the manifest says it may be skipped.

### Hephaestium (code)

The first thing hephaestium ships is a command-line tool, before any control
plane, so that `thestacks` can use the extracted harness by hand:

- `manifest check` validates a manifest against the schema.
- `gate run <name>` runs a manifest gate and emits a structured result.
- `lint` replaces the three near-identical lint hooks with one dispatcher
  driven by the manifest's components.
- `sync` updates the skills lock.

It should be written in Rust, because the sandbox executor is Rust and will
run the same gates inside a workload. The gate runner is the seed of the
executor, not a separate tool.

The control plane then takes over, in this order: run records and transcripts,
workspace creation, the review fan-out, the red-first check, test custody,
revision cycles, campaign and epic roll-up.

## The roles

You asked whether the orchestrator and staff engineer should merge or split.
After reading them with the principal engineer, I recommend neither. Today a
change passes up to four generalist checks (the orchestrator's own evidence
table, the testing coordinator, the principal engineer and the staff engineer)
and one or more stack reviewers. I propose one persona, one review contract
with lenses, and a runtime.

| Today | Becomes | Why |
|---|---|---|
| Orchestrator (1,173 lines) | The runtime's state machine, plus a thin `conduct` skill for manual use | Most of it is control flow, state files and gate order. What remains is planning judgement and how to brief a specialist. |
| Stack reviewers, contract reviewer, UX reviewer, `gdpr-review` | Lenses under one reviewer contract | Seven reviewers already share axes 0 to 8 with the same wording. The contract is stated once; a lens supplies only its checks. |
| Principal engineer per-issue gate | A `system` lens, blocking on P0 | Its completion check duplicates `completion-audit` and its standards check duplicates the stack lenses. What is unique is the cumulative-diff view. |
| Principal engineer deep dive | An `ops-readiness` audit skill, plus Insights in the runtime | "Adopt each reviewer's lens" is weaker than running the lenses. Its retro analysis reads files the runtime will hold as data. |
| Testing coordinator's check that each test would fail if the feature were removed | A `test-truth` lens that uses the mutation probe, blocking | Today this is judged by reading in one place and by probing, advisory, in another. Probing is the stronger instrument. |
| Staff engineer shadow review | A `design` lens, advisory | Keeps the deliberate rule: mandatory to run, advisory in verdict. |
| Staff engineer (1,683 lines) | A `steward` persona of about 150 lines, with its instruments and modes as skills | The value system, tone, evidence standard and severity registers are the persona. Everything else is method. |

A lens declares whether its verdict blocks. The runtime selects lenses from
the touched paths and pins every review to a commit, as Forge's `work-on`
skill does. That is what closes the "42 of 43" gap.

Findings share one schema (lens, severity, blocking, evidence). The two
severity vocabularies stay, because they mean different things: P0 to P3 for
compliance and the four design registers for taste.

## Skill inventory for athenaeum

Target skills, where each comes from, and what leaves it.

| Skill | Source | Leaves it |
|---|---|---|
| `scope-request` | skill, as is | The story and architecture paths, to the manifest |
| `create-ticket` | `create-issue`, `issues/TEMPLATE.md` | Local file numbering. It writes a GitHub issue with dependencies. |
| `plan` | Orchestrator phase 1 and its three planning gates, Plan Style Guide | The state file |
| `brief-specialist` | Subagent Invocation Protocol, the shared specialist sections | MCP progress calls |
| `test-first` | Specialist Test-First Protocol, orchestrator 2A | The pasted-evidence check, to the runtime |
| `dod-evidence` | Orchestrator 2A-iv and 2B-ii | Nothing; this is judgement |
| `review` | Reviewer template, generic reviewer, review protocol | Routing, to the manifest and runtime |
| `feature-completeness` | skill, as is | Stack names in the trace |
| `test-audit` | skill | The fixed 13-layer grid, to the manifest |
| `write-validation-test` | skill sections 1 to 3 | Sections 4 and 5, to the Elixir pack and `thestacks` |
| `completion-audit` | skill, `completion-bar.md` | The issue-file checks that GitHub makes unnecessary |
| `verify-and-followup` | skill | The gate choice, to the manifest |
| `commit-style`, `working-tree-hygiene` | Orchestrator guides | |
| `conduct` | What is left of the orchestrator | State, stops and worktree handling, to the runtime |
| `steward` | Staff role, tone, values, evidence standard, severity, boundaries | Stack-Specific Expression and the repository recipes |
| `mutation-probe` | Staff evidence standard | Revert-by-Edit rules, once the runtime gives probes a throwaway workspace |
| `wiring-trace` | Staff Wiring Trace | The boundary list, to packs and the manifest |
| `drive` | Staff "The Drive" | Preview and auth recipes, to the manifest |
| `test-critique`, `simplification`, `bug-ladder` | Staff sections | |
| `exemplars` | `reference/exemplars.md`, the Reference Corpus method | The Elm exemplars, to a taste pack; the translation table, to `thestacks` |
| `survey`, `phase-audit`, `campaign`, `execute-campaign` | The four staff mode skills and Modes A, C, D, E | `wave-status` calls, to runtime queries |
| `epic` | Orchestrator Epic Parallel Execution | The epic state file |
| `ops-readiness` | Principal engineer deep dive | The hard-questions list, which is all `thestacks` |

Retired outright: `finalize-pr`, the local-issue MCP tools, `get_plan_status`,
the worktree tools, `get_feedback_summary`, `pre-push` and its three helper
scripts, `wave-status.sh`, and `docs/agents/feedback/`.

## Phases

Each phase leaves `thestacks` working. Nothing is deleted from it before
phase 4.

### Phase 0: protect and baseline

- Back up `thestacks/issues/` and `thestacks/plans/`. They are gitignored, so
  about 275 files plus 151 completed issues exist only on this machine.
- Freeze a replay corpus: a set of completed `thestacks` issues, each with its
  base commit, its ticket text and the tests that proved it. This is the
  baseline the extracted harness is measured against, and it has to be taken
  before the harness changes.
- Decide the open questions at the end of this document.

Exit: the backup exists and the corpus is listed with base commits.

### Phase 1: skeleton, manifest and the portable skills

- Athenaeum: repository layout, the citation check in CI, the manifest schema
  with `thestacks` as the worked example.
- Hephaestium: the Rust command-line tool with `manifest check`, `gate run`,
  `lint` and `sync`.
- Move the skills that are already portable: `scope-request`,
  `feature-completeness`, `completion-audit`, `verify-and-followup`,
  `test-audit`, `write-validation-test`, and the completion bar.
- A real repository gains a manifest and a lock, and consumes these skills from
  athenaeum. Changed 2026-11-17: this is `gazebolang`, not `thestacks`. It is a
  second stack (Rust) and not the repository the harness was extracted from, its
  gates are simple, and `thestacks` keeps its original harness untouched, so the
  replay corpus baseline stays valid. Adopting `thestacks` is part of phase 4.

Exit: `gate run` passes in `gazebolang` for its real gates, and one real ticket is
completed there using only athenaeum's copies of the moved skills.

### Phase 2: contracts and packs

- Write the specialist and reviewer contracts once, from the canonical wording
  the reader extracted.
- Fix the Axis 0 mismatch and put the revision-cycle cap in the contract.
- Build the packs. Each specialist and reviewer shrinks to its stack content;
  product inventories move to the manifest or stay in `thestacks`.
- Resolve the contradictions listed above as each file is moved, not after.

Exit: a `thestacks` change is reviewed by lenses drawn from the packs, and no
athenaeum file names a `thestacks` module.

### Phase 2a: the repository baseline

Added 2026-11-16. Every repository the maintainer creates gets the same
non-negotiables: CI that runs every test, linter and security check;
Dependabot; documentation; GitHub's recommended community files; and a
protected default branch. Today that is done by hand each time. Hephaestium
and Athenaeum were set up that way on 2026-11-16, and the result already shows
the cost: `release.sh`, `check-doc-links.sh` and most of `ci.yml` exist as two
copies, and both repositories lack checks that The Stacks has.

It belongs here, after the packs exist and before the role work, because it is
a pack plus a small amount of tooling, and it needs neither the runtime nor
the steward.

**What it is made of**

- **A baseline contract in Athenaeum.** One list of what every repository must
  have, each item stated so that it can be checked: a file that exists, a
  workflow job that runs, a repository setting with a value, a rule on the
  default branch. Like the manifest, it comes with cases.
- **A `baseline` pack.** The community files and issue forms as templates with
  the repository's name, licence and contact route as the only variables, and
  the security checks every repository runs whatever its stack.
- **Per-stack additions in each stack pack.** The Rust pack brings format,
  lint, test, audit and licence checks for Rust; the Elixir pack brings its
  own. A repository's CI is the baseline plus the packs its manifest names.
- **Reusable workflows instead of copies.** The release workflow, the
  conventional-commit check and the link check become workflows a repository
  calls at a pinned Athenaeum tag, so there is one copy to fix.
- **Settings as data.** The rulesets and repository settings applied by hand
  on 2026-11-16 become files, applied and compared by the command-line tool.
- **Two skills.** `bootstrap-repository` stands a new repository up from the
  baseline. `baseline-audit` reports where an existing one has drifted.
- **Two commands.** `heph baseline check` compares a repository's files and
  its GitHub settings with the contract and reports drift as a gate result.
  `heph baseline apply` makes the settings match.

**Where the content comes from**

- The files, settings and rulesets created for Hephaestium and Athenaeum.
- The Stacks' `ci.yml`, which already runs the fullest set: secret scanning,
  Dockerfile and workflow linting, static analysis, infrastructure and image
  scanning, migration safety, software bills of materials, licence checks,
  CodeQL and Scorecard.
- GitHub's community standards checklist and its security recommendations,
  read at the time the contract is written, not from memory.

**Known gaps to close when this is built**

Hephaestium and Athenaeum currently have none of: CodeQL, Scorecard, a secret
scan in CI, workflow linting in CI, or a dependency audit and licence check
for Rust. GitHub's own secret scanning and Dependabot alerts are on.

Exit: a new repository is created from the baseline with one command and
passes `heph baseline check`; Hephaestium, Athenaeum and The Stacks each pass
it or have a recorded exception; and the duplicated scripts and workflows in
Hephaestium and Athenaeum are gone.

A later step, once the runtime exists: Hephaestium refuses to dispatch to a
managed repository that fails the baseline's branch rules, as Forge does.

### Phase 3: the steward and the conductor

- Split the staff engineer into the `steward` persona, its instruments and its
  modes.
- Fold the principal engineer into the `system` lens and `ops-readiness`.
- Reduce the orchestrator to `plan`, `brief-specialist`, `dod-evidence`,
  `epic` and a thin `conduct` skill that calls `gate run`.

Exit: a campaign wave runs in `thestacks` from athenaeum alone.

### Phase 4: cut `thestacks` over

- Move open tickets to GitHub issues with native dependencies and sub-issues.
- Delete the originals: `docs/agents/`, the 14 skills, `scripts/mcp/`, the
  retired hooks and scripts.
- `AGENTS.md` and `CLAUDE.md` shrink to pointers and product rules.

Exit: `thestacks` holds only its manifest, its lock, its own gates and its
product documents.

### Phase 5: the runtime takes the gates

One at a time, each proved against the replay corpus before the next:

1. Run records, transcripts and cost for every workload.
2. Workspace creation; goal documents are committed to the repository, so the workspace has them.
3. Review fan-out by touched paths, pinned to a commit, with required lenses.
4. The red-first check run by the runtime.
5. Test custody: tests from one run mounted read-only into the next.
6. Revision cycles and automatic diagnosis.
7. Campaign, epic and child roll-up as a query.

Exit per item: the matching prompt text is deleted from the skill, and the
corpus shows no regression.

### Phase 6: measure the harness itself

- Record which skills each run loaded and hash them into the run's
  configuration, as Forge does.
- Replay the corpus with one skill removed or changed at a time.
- Re-run the execution-model trial properly.

This is the gap your own notes name: the harness's value is demonstrated but
not measured.

## What stays in `thestacks`

The manifest and lock; the 43 product-specific `check-*.sh` gates;
`bootstrap-worktree.sh`, `deploy-preview.sh` and the other gate commands; the
product inventories now inside the specialists; the partner agent's content;
the GDPR bindings for `gdpr-review`; the design tokens; the hard-questions
list; and `notes/`.

## Risks and things not verified

- **Manual mode has to keep working** until phase 5. That is why `conduct`
  survives phase 3 and why gates are commands from phase 1.
- **The reader reports are second-hand.** I did not read the packs, MCP server
  or scripts myself. The `wave-status` crash and the `sobelow` exit behaviour
  were inferred from code, not observed.
- **Which execution path the orchestrator uses today is unknown.** The
  documents prescribe Agent Teams; the recorded state shows worktree
  subagents.
- **Splitting long specs may change behaviour** in ways nobody will notice
  without the replay corpus. That is the reason phase 0 comes first.
- **The Cortex adapter is out of scope here** and stays documentation-only, per
  your instruction.

## Decisions needed

1. **Human stops.** `thestacks` has a mandatory stop after the plan, after
   every phase commit and at completion. An unattended runtime cannot wait
   mid-run. Proposed: approval of the ticket, an optional plan approval for
   tickets labelled as needing one, and review of the pull request. Phase
   commits stop nobody.
2. **Epics.** Keep the integration branch with one final pull request, or
   follow Forge with one pull request per ticket to the default branch.
   Proposed: keep the integration branch, with each child merged into it by
   its own pull request, because "a child green in isolation can break
   integration" is a recorded lesson.
3. **The roles table above.** In particular, whether the principal engineer
   should disappear as a named role.
4. **Where the command-line tool lives.** Proposed: hephaestium, in Rust.
5. **Migrating old tickets.** Whether completed issues go to GitHub or stay as
   an archive, and whether any contain security findings that should not be
   public if `thestacks` is or becomes a public repository.
6. **The taste pack.** Whether the Czaplicki, Feldman, Kelley and Cro corpus
   is part of athenaeum's core or an optional pack.
