# Harness extraction, step 1: classification

Every file of the agent harness in `~/thestacks`, classified by where it goes
when the harness is extracted into something reusable across repositories.

Source: `thestacks` at branch `refactor/vision-redesign-and-writing-assistant`,
read on 2026-11-16. Nothing in `thestacks` was changed.

## How this was done, and how far to trust it

- The inventory is the tracked files under `AGENTS.md`, `CLAUDE.md`,
  `.mcp.json`, `.claude/`, `docs/agents/`, `scripts/mcp/`, `scripts/hooks/`,
  and the harness-facing scripts in `scripts/`. That is 89 files and about
  17,500 lines.
- Each file was classified from its headings, its skill description or header
  comment, and a count of lines mentioning a `thestacks`-specific term
  (Elixir, Elm, Oban, proto, Fly, Neon, ISBN, GDPR, dbt, Modal, Stacks and
  similar). The count is in the "Stack" column as mentions / total lines.
- Only the two largest specs were classified section by section, and that was
  from their headings. No file was read in full. A class marked `?` is a guess
  that step 2 has to confirm by reading the file.

## Classes

| Class | Meaning | Destination |
|---|---|---|
| **G** | Generic process. Says nothing a different repository would disagree with. | The shared skills repository |
| **P** | Stack pack. True for any repository on that stack (Elixir, Elm, Postgres, protobuf and so on). | A per-stack pack in the shared repository, opted into by a consumer |
| **R** | Repository-specific. Names this product's modules, paths, deploy or domain. | Stays in `thestacks`, most of it as manifest values |
| **X** | Replaced. The runtime does this itself, so the file is retired, not moved. | Deleted once hephaestium covers it |

A file marked with two classes has to be split.

## Findings that change the plan

1. **The specialist and reviewer specs are one template filled in per stack.**
   All 9 reviewers share the headings `Review Axes`, `Review Process`,
   `Review Report Format` and `Severity Guide`. Of the 11 specialist specs, 11
   share `Context Loading Requirements` and `Completion Report Format`, and 10
   share `Test-First Protocol`, `Self-Review` and `Pre-approved Commands`. The
   text under the headings differs. So the contract (what a specialist must
   report, what a reviewer must return) is G and can be stated once, and each
   spec shrinks to its stack content.
2. **The feedback loop was designed and never used.** All 10 files in
   `docs/agents/feedback/` are the 22-line template with zero entries. The
   orchestrator is told to append to them on every `NEEDS_REVISION`, and
   `get_feedback_summary` exists to read them. This is the clearest case for
   moving a rule from a prompt to the runtime.
3. **Most of the skills are already portable.** 11 of the 14 have 7 or fewer
   stack mentions. Their coupling is to file locations (`issues/TEMPLATE.md`,
   `docs/implementation-mapping.md`, `notes/`, `just wave-status`), which a
   manifest can supply.
4. **The local issue tracker is the largest single coupling.** The MCP
   server's issue tools, `finalize-pr`, `create-issue`, the hook scripts that
   mirror issue files to GitHub, and about 275 files under `issues/` and
   `plans/` all assume tickets are markdown files in the repository. Whether that survives is the
   first decision below.
5. **The two big specs hold the generic value and need splitting.**
   `orchestrator-agent.md` (1,173 lines) and `staff-engineer-agent.md` (1,683
   lines) are about 96% and 95% free of stack terms, but each mixes process,
   repository recipes and state handling in one file.

## Root and Claude Code configuration

| File | Lines | Stack | Class | Note |
|---|---|---|---|---|
| `AGENTS.md` | 142 | 32 | G + R | The registry and routing table become manifest data. The review protocol is G. |
| `CLAUDE.md` | 158 | 49 | R | Stays. Its MCP, hooks, agent-system and worktree sections shrink to pointers. |
| `.mcp.json` | 8 | 0 | R | Points at wherever the extracted server lands. |
| `.claude/settings.json` | 56 | 4 | R | The two hook entries call pack scripts. The permission list is this repository's own. |
| `.claude/hooks/post-tool-lint.sh` | 180 | 14 | G + P | A generic per-file dispatcher plus one formatter rule per stack. |

## Skills (`.claude/skills/*/SKILL.md`)

| Skill | Lines | Stack | Class | Note |
|---|---|---|---|---|
| `completion-audit` | 123 | 1 | G | |
| `feature-completeness` | 102 | 0 | G | |
| `scope-request` | 49 | 0 | G | |
| `staff-campaign` | 267 | 7 | G | |
| `staff-review` | 73 | 5 | G | Names the exemplar corpus, which moves with it. |
| `staff-survey` | 61 | 4 | G | |
| `staff-execute` | 194 | 13 | G | Calls `just wave-status` and `gdpr-review`; both become manifest hooks. |
| `staff-phase-audit` | 75 | 2 | G | Bound to `docs/implementation-mapping.md` and `notes/`; paths come from the manifest. |
| `verify-and-followup` | 29 | 7 | G | The gate command comes from the manifest. |
| `create-issue` | 69 | 2 | G | Drafts from `issues/TEMPLATE.md`; needs the tracker decision. |
| `finalize-pr` | 152 | 3 | G or X | Moves local issue files and mirrors them to GitHub. Mostly disappears if tickets are GitHub issues. |
| `test-audit` | 44 | 4 | G + R | The audit method is G. The "13-layer" grid is this repository's. |
| `write-validation-test` | 89 | 15 | G + P ? | |
| `gdpr-review` | 108 | 24 | P + R | A privacy pack (erasure, export, consent, leakage) with this product's module names as bindings. |

## Orchestrator and generic agents (`docs/agents/`)

| File | Lines | Stack | Class | Note |
|---|---|---|---|---|
| `orchestrator-agent.md` | 1,173 | 40 | G + R + X | See the section split below. |
| `orchestrator/researcher-agent.md` | 70 | 3 | G | |
| `orchestrator/reviewer-agent.md` | 114 | 10 | G | Already titled "Generic". Becomes the reviewer contract. |
| `principle-engineer-agent.md` | 274 | 27 | G + R ? | |
| `staff-engineer-agent.md` | 1,683 | 79 | G + R | See the section split below. |
| `reference/exemplars.md` | 186 | 35 | G + R | The corpus is G. The "exemplar property to this codebase" table is R. |
| `standards/completion-bar.md` | 114 | 7 | G | |
| `decisions/*` (5 files) | 770 | 87 | G | The recorded trial of three execution models. Travels with the harness as its history. |
| `feedback/*` (10 files) | 220 | 6 | X | Empty templates. Replaced by a diagnosis recorded per failed run. |

### `orchestrator-agent.md` by section

| Sections | Class | Note |
|---|---|---|
| Role, Context Conservation, Subagent Invocation Protocol, Stopping Rules | G | |
| Phase 0 and Phase 1 with its three planning gates | G | |
| Phase 2A (test writing, failing-test gate, implementation, completion-report gate) | G | The failing-test gate is a runtime check candidate. |
| 2B-i regression gate, 2B-ii spec coverage gate | G | Gate slots; the command comes from the manifest. |
| 2B-iia fresh database, 2B-iii preview deploy and E2E, 2B-iv preview cleanup | G + R | The slot is G and conditional. The commands are R. |
| 2C review, 2D act on review, 2F principal gate, shadow review | G | The two-cycle cap and the verdict become runtime state. |
| Epic Parallel Execution (integration branch, DAG, batched stops, merge discipline) | G | |
| Plan Style Guide, Git Commit Style Guide, Working Tree Hygiene | G | Each is a small skill of its own. |
| Domain Routing | R | Manifest data. |
| Hybrid Execution Model, Agent Queuing Constraint, Parallel Phases via Agent Teams, Teammate Cleanup Fallback | G | Specific to Claude Code. Belongs to that harness adapter, not to the process. |
| Session Resume, State File, Epic state file, State Tracking | X | The runtime owns run state. |
| Workspace Startup, Worktree Path Isolation | X | The runtime creates the workspace. A manual mode still needs a short version. |

### `staff-engineer-agent.md` by section

| Sections | Class | Note |
|---|---|---|
| Role, Tone Contract, Value System (5 parts), Severity Taxonomy | G | |
| Reference Corpus method, citation form, guardrails | G | |
| Shift Detection Left (the bug-catching ladder) | G | |
| Evidence Standard, mutation-probe protocol | G | |
| Test Critique (smell taxonomy, verdicts, consolidation) | G | |
| The Wiring Trace, zero-row sweep, silent-success detection | G ? | The method reads as generic; the sweep recipes may name this schema. |
| Simplification | G | |
| The Drive, Comprehensive Walkthrough, Walkthrough Ledger, registers | G | |
| Mode A survey, Mode B shadow review, Mode C phase assessment, Mode D campaign, with their report formats | G | Each mode already has a skill; the mode text should live in that skill. |
| Stack-Specific Expression | R | A table of what the values mean per layer of this codebase. |
| Running things safely in this repo, Getting a preview stack up, Authenticating the drive | R | Recipes. Manifest commands or a repository runbook. |
| Goal Grounding (`notes/`) | G + R | The practice is G; the path is manifest data. |

## Stack specialists, reviewers and standards

| File | Lines | Stack | Class | Note |
|---|---|---|---|---|
| `elixir-agent.md` | 214 | 70 | P + R | Stack conventions are P. Owned contexts, controllers and workers are R. |
| `elm-agent.md` | 203 | 50 | P + R | |
| `python-agent.md` | 174 | 22 | P + R | |
| `rust-agent.md` | 208 | 24 | P + R | |
| `database-agent.md` | 187 | 50 | P + R | Postgres, Ecto and dbt. |
| `protobuf-agent.md` | 223 | 73 | P + R | |
| `platform-agent.md` | 214 | 50 | P + R | Fly, Docker, Nix, GitHub Actions. |
| `security-agent.md` | 177 | 40 | P + R | |
| `testing-coordinator-agent.md` | 199 | 46 | P + R | |
| `partner-agent.md` | 132 | 30 | R | A product domain, not a stack. |
| `reviewers/elixir-reviewer.md` | 221 | 48 | P + R | |
| `reviewers/elm-reviewer.md` | 214 | 39 | P + R | |
| `reviewers/python-reviewer.md` | 225 | 15 | P | |
| `reviewers/rust-reviewer.md` | 220 | 19 | P | |
| `reviewers/database-reviewer.md` | 252 | 53 | P + R | |
| `reviewers/protobuf-reviewer.md` | 235 | 61 | P + R | |
| `reviewers/platform-reviewer.md` | 221 | 31 | P + R | |
| `reviewers/contract-reviewer.md` | 176 | 47 | P + R | Cross-boundary data shapes; belongs with the protobuf pack. |
| `reviewers/ux-reviewer.md` | 169 | 13 | G ? | |
| `standards/code-quality.md` | 239 | 44 | G + P | Deliverable conventions and cross-cutting rules are G. Each language section goes to its pack. |
| `standards/testing.md` | 377 | 71 | G + P + R | "Negative assertions" and "Mandatory testing protocol" are G. The layers are P. Mock wiring and commands are R. |
| `standards/migrations.md` | 89 | 8 | P | Postgres pack. |
| `standards/protobuf.md` | 189 | 42 | P | |
| `standards/security.md` | 200 | 31 | P + R ? | |
| `standards/dashboards.md` | 69 | 3 | P ? | |

## MCP server (`scripts/mcp/`)

| Tool or file | Class | Note |
|---|---|---|
| `get_issue`, `list_issues`, `next_issue_number`, `update_progress`, `create_issue`, `draft_issue` | G or X | A local-markdown tracker adapter. Retired if tickets are GitHub issues. |
| `get_plan_status` | X | Reads `plans/*-state.json`, which the runtime replaces. |
| `get_agent` | G | Serves a spec by name. |
| `run_test_suite` | G | Per-domain commands come from the manifest. |
| `create_worktree`, `remove_worktree` | X | The runtime creates workspaces. Kept for manual mode. |
| `get_feedback_summary` | X | Reads the empty feedback logs. |
| `run_e2e_gate` | R | Wraps `scripts/deploy-preview.sh` (Neon branch, Fly preview, Playwright, DAST). |
| `generate_image` | R | Not part of the harness. |
| `dod_templates.py` (58 lines) | P + R ? | |
| `test_project_tools.py` (657 lines) | split | Follows the tool each test covers. |
| `server.sh`, `requirements.txt`, `README.md` | G | |

## Hooks and harness scripts

| File | Lines | Stack | Class | Note |
|---|---|---|---|---|
| `scripts/hooks/pre-commit` | 213 | 33 | G + P | Dispatcher plus per-stack linters. |
| `scripts/hooks/lib/pre-stop-lint.sh` | 252 | 35 | G + P | Same split. |
| `scripts/hooks/pre-push` | 62 | 0 | X | Creates the GitHub issue and draft pull request and posts a CI table. The runtime owns the pull request. |
| `scripts/hooks/lib/issue-file.sh` | 115 | 0 | X | Local issue files. |
| `scripts/hooks/lib/create-issue-and-pr.sh` | 101 | 0 | X | |
| `scripts/hooks/lib/check-issue-evidence.sh` | 83 | 0 | G ? | The evidence check is worth keeping as a runtime gate. |
| `scripts/hooks/lib/update-pr-ci.sh` | 199 | 2 | X | |
| `scripts/hooks/lib/post-deployed-e2e-to-pr.sh` | 51 | 0 | X | |
| `scripts/install-hooks.sh` | 55 | 1 | G | |
| `scripts/bootstrap-worktree.sh` | 116 | 15 | R | Becomes the manifest's workspace bootstrap command. |
| `scripts/wave-status.sh` | 1,313 | 20 | G | Reads campaign state. The largest generic script; a candidate to become a runtime query. |
| `scripts/campaign-residue.sh` | 324 | 0 | G | |
| `scripts/check-tracker-refs.sh` | 352 | 5 | G | "Code must not cite tracker ids." |
| `scripts/check-script-wiring.sh` | 328 | 6 | G | "Every script has a caller." |
| `scripts/check-mapping-truth.sh` | 281 | 3 | G | Bound to the implementation-mapping document; path from the manifest. |
| `scripts/check-phase-scheme.sh` | 97 | 0 | G | Same binding. |
| `scripts/check-prose-assertions.sh` | 165 | 18 | P | Elm test assertions. |

## Outside this inventory

- **The other 43 `scripts/check-*.sh` gates** are R and were not
  classified. Some names suggest a generic lesson inside a specific check
  (`check-e2e-vacuous-guards`, `check-guard-is-unbypassable`,
  `check-e2e-repeatability`). They deserve their own pass.
- **`issues/` (about 120 files) and `plans/` (156 files, 66 of them state
  files)** are data, not harness, and are not tracked in git, so they exist
  only in this checkout. `issues/TEMPLATE.md` is G.
- **The `justfile` recipes** `run`, `doctor`, `bootstrap-worktree`,
  `install-hooks`, `wave-status` and `campaign-residue` are R wrappers.

## Decisions

Decided on 2026-11-16:

1. **Tracker: GitHub issues only.** Every file marked "G or X" above is X.
   No local-markdown tracker adapter is written.
2. **The shared skills live in a repository of their own**, synced into each
   consumer with a lock file. Its name is not settled.

Open:

3. **What becomes of the orchestrator and staff engineer roles.** Options on
   the table: split each into small skills, merge them into one better role,
   or both. The section tables above imply about 8 skills from the staff
   engineer and about 10 from the orchestrator if they are only split.
