# Hephaestium

> A software factory that measures its own agents.

Hephaestium dispatches coding agents against the tickets of the repositories it
manages, runs each one as an isolated workload, and records what it did and
what it cost. Its reason to exist is the part most agent tooling leaves out:
checking, on the same tickets, whether a change to a prompt, a skill or a model
made the agents better or worse.

> **Status: the control plane takes approved tickets from one repository, runs agents on them, opens pull requests, revises them when checks fail or the base moves, reviews them under lenses, merges when green, and can judge a merged ticket against its requirements. Not yet built: an HTTP API, the dashboard, OpenTelemetry, the replay corpus, and a container for a workload. See [the roadmap](https://github.com/erinversfeldcodes/hephaestium/issues/80).**
> The source is publicly visible under a restrictive licence. You may read it,
> but may not use, copy or distribute it. See [LICENSE](./LICENSE).

[Why](#why) · [How it fits together](#how-it-fits-together) · [What works today](#what-works-today) · [What is different](#what-is-different) · [Planned stack](#planned-stack) · [Roadmap](#roadmap) · [Releases](#releases) · [Prior art](#prior-art) · [Feedback](#feedback) · [Licence](#licence)

## Why

Hephaestium grew out of the agent harness inside
[The Stacks](https://github.com/erinversfeldcodes/thestacks): about 17,500
lines of role specifications, skills, hooks and scripts that drive Claude Code
through planning, test-first implementation, review and completion. It was inspired by [Rameez Khan's presentation of Forge](https://github.com/rameezk/forge), but built according to my preferred tool-chain and to focus on things I care about.

The original harness works but like all software projects has areas for growth. For example, every rule in
it is an instruction to an agent, and an instruction can be skipped:

- An audit of one campaign found 42 of 43 tickets had a design review and only
  1 had the stack review the design review deferred to.
- Waves of work were reported complete when they were not.
- A feedback log every failed review was meant to append to has ten files and
  no entries.

The harness's value was demonstrated but never measured. There is no baseline
and no way to tell which of its instructions carry weight. Hephaestium is the
runtime that enforces those rules itself and measures the result.

## How it fits together

```mermaid
flowchart TB
    maintainer["<b>Maintainer</b><br/>[Human]<br/>Approves tickets, reviews pull requests"]
    repo["<b>Managed repository</b><br/>[GitHub]<br/>Tickets, code, a manifest"]
    athenaeum["<b>Athenaeum</b><br/>[Content]<br/>Skills, contracts, stack packs"]
    heph["<b>Hephaestium</b><br/>[Runtime]<br/>Dispatches workloads, enforces gates, records runs"]
    runtime["<b>Agent runtime</b><br/>[pi, Claude Code, Cortex Code]<br/>Runs the model loop inside a workload"]

    maintainer -- "approves and reviews" --> repo
    repo -- "pins a revision of" --> athenaeum
    heph -- "polls tickets, opens pull requests" --> repo
    heph -- "loads skills from the pinned revision" --> athenaeum
    heph -- "runs, isolated" --> runtime
```

- **[Athenaeum](https://github.com/erinversfeldcodes/athenaeum) is content.**
  It holds the skills, the specialist and reviewer contracts, and a pack per
  stack. It contains no code.
- **Hephaestium is code.** It reads tickets, creates workspaces, runs agents,
  runs gates, fans out reviews and keeps the record.
- **A managed repository describes itself in a manifest:** its components, its
  gate commands, how to bootstrap a workspace and where its documents live.

The vocabulary is defined in [`docs/CONTEXT.md`](./docs/CONTEXT.md).

## What works today

`heph`, the command-line tool, checks a managed repository's manifest against
the schema published by Athenaeum, and runs the gates it declares:

```
$ heph manifest check
.athenaeum/manifest.toml: $.gates.regression: Additional properties are not allowed ('when_path' was unexpected)
```

It exits 0 for a valid manifest, 1 for an invalid or unreadable one, and 2 for
a command line it cannot understand. The schema is compiled in from a pinned
Athenaeum release, and that release's conformance cases are run as `heph`'s
own tests, so the tool cannot disagree with the contract it was built for.

`heph gate run` runs a gate the manifest declares and prints what happened as one
line of JSON that follows Athenaeum's gate result contract:

```
$ heph gate run regression
{"schema_version":0,"gate":"regression","outcome":"passed","command":["just","ci"],"exit_code":0,"duration_ms":412803}
```

It puts the manifest's toolchain wrapper in front of the command, stops the gate
and everything it started if it runs past its timeout, and skips a gate that does
not apply to the files named with `--changed`. It exits 0 if the gate passed or
was skipped, 1 if it failed or timed out, and 3 if it could not be run. See
[ADR-0011](./docs/adr/0011-a-gate-run-reports-one-line-on-stdout-and-stops-everything-it-started.md).

`heph lint` runs the lint commands of the components a change touches, each from
its component's root and under the same wrapper, and prints each as a gate result
named `lint:<component>:<n>`. Every command runs even if an earlier one fails, so
one run reports every finding. See
[ADR-0012](./docs/adr/0012-lint-commands-run-as-gates-named-for-their-component.md).

`heph lenses --changed PATH...` says which review lenses a change needs. It reads the
files the way `heph lint` does, by each component's `paths`, and prints one line of
JSON: the packs those components name, each with the components that named it, then
the touched components that name no pack and the files no component owns. Those last
two are what no lens will look at, so they are said and not left out. It needs at
least one `--changed`, because a change with no files is not a change that needs
every lens. Nothing runs a review from it yet; see issue #105.

`heph sync` makes the skills a repository vendors in `.athenaeum/skills/` match its
lock, which pins an Athenaeum release by tag and commit, and links them where an
agent runtime looks. It refuses a tag that has moved and never overwrites what it
did not create. `--check` reports drift and changes nothing, and `--update` moves
the pin to a newer release; the `athenaeum` crate's tag moves with it, and Dependabot is told to
ignore that crate (`.github/dependabot.yml`), because with its cooldown it proposed an older tag
than the pinned one (v0.29.0 for v0.36.0, 2026-12-09; the cause is inferred and unconfirmed). See
[ADR-0013](./docs/adr/0013-sync-vendors-the-pinned-skills-and-never-overwrites-what-it-did-not-create.md).

`heph baseline check` checks a repository's working tree against the baseline, the
list of what every repository must have, and prints a gate result named `baseline`
with an outcome for each item: satisfied, unsatisfied, excepted with a reason, not
applicable, or not checked. It answers the items that files and workflows can, and
says plainly which ones need GitHub. With `--settings` it also reads the repository's
settings and default-branch rulesets from GitHub, read-only, by running `gh`. A
`required` item that is unsatisfied fails the check. See
[ADR-0015](./docs/adr/0015-the-baseline-check-reads-the-tree-and-says-what-it-did-not-check.md)
and
[ADR-0016](./docs/adr/0016-github-is-read-through-gh-and-what-it-does-not-say-is-not-a-finding.md).

`heph baseline apply` writes the files a repository is missing, from the baseline's
templates with the repository's name, owner, licence holder and contact filled in. It
also writes a `dependabot.yml` for a repository that has none, with an entry for each
ecosystem and directory it finds; one that exists is never edited, and `heph baseline
check` names the entries it lacks. It
never overwrites a file and never writes through a link, writes nothing unless it can
write everything, and ends by saying what is still unsatisfied. `--dry-run` shows what
it would write. See
[ADR-0017](./docs/adr/0017-the-baseline-apply-writes-only-what-is-missing-and-only-when-it-can-write-all-of-it.md).

`heph baseline apply --settings` is the one command that changes GitHub: it turns on
the settings the baseline asks for and creates a default-branch ruleset where none
covers the branch. It changes nothing unless given `--yes`, prints the exact requests
first, and never modifies a ruleset that exists. See
[ADR-0018](./docs/adr/0018-changing-github-is-an-explicit-act-and-never-modifies-what-exists.md).

`heph workload TICKET` builds the workload for a ticket on the repository you are in
and prints it as JSON, which is what `executor run` takes. The repository is the
`origin` of the checkout (or `--repo`); the run starts from the tip of the default
branch on GitHub and not from your checkout, because a run clones from GitHub and sees
only what is pushed, and it warns when your checkout is somewhere else. The ticket must
be an open issue. You are the approver: the workload names the signed-in GitHub user and
the time, unless `--approver` names a login and `--approved-at` a time, which is how the
control plane records the maintainer who labelled the ticket. It changes nothing and runs nothing.

**Running in a container.** `executor run --container IMAGE` (or `HEPH_CONTAINER`) runs the agent, the
setup steps and the gates each in a Docker container of that image, with the run's work directory
mounted at the same path and nothing else: not your home, not the worker's files, not its device
token. The variables the run holds are passed by name, so no value is in a command line; the
container runs as your user, with no capabilities and no way to gain any. Its network must be
limited: `--container-network NAME --container-proxy URL` name an internal Docker network and the
proxy on it that allows only the hosts in `docs/container-allowlist.txt` (`scripts/container-network.sh up`
makes both), or `--container-open-network` says that it is not limited. Git, which holds the
credential that clones and pushes, is never run in a container. The image holds the agent's own
program and the project's tools. Without the flag a run is as it always was.

`heph run TICKET` is the one command: from inside any project, in any directory of its checkout, it finds the repository from the checkout's `origin` remote (a directory that is not a checkout, or whose origin is not on github.com, is refused and told to name the repository with `--repo OWNER/NAME`) and builds the ticket's
workload as `heph workload` does, runs the executor on it with delivery, shows what is
happening one line at a time (the workspace, what the agent says and does, each gate,
the pull request), and ends with the outcome, the cost, a line for each step the record lists (what it was, what a reading ended in, and what it spent, each unit written apart) and the pull request. The run is
kept in a directory of its own outside your project, under
`~/.local/state/hephaestium/runs/` (or `$XDG_STATE_HOME`), with the workload, the events,
the executor's output, the run record and the workspace. The workspace (a full
checkout, which can be gigabytes) is deleted when the run completes; a run that ended
any other way keeps it for `--keep-hours` (`HEPH_WORKSPACE_KEEP_HOURS`, else 1), and
the next `heph run` deletes it then, going by each run's own record. Each removal is said, with the space it
freed. The tokens are found in the
environment or in `~/.config/hephaestium/github-token` and `claude-token`; what
each needs, and how to make it, is in [`docs/tokens.md`](./docs/tokens.md). It exits 0
if the workload completed and 1 if it ended any other way. When a run's work was done and delivering
it failed, `heph run --resume <id or path>` delivers that workspace without running the agent again,
while the checkout is still there. Interrupting it (Ctrl-C, or a
termination signal) stops the agent and everything it started, and the run ends
`cancelled`, with its record written.

Postgres is the version `flake.nix` names, which is production's. `nix develop` puts it on the path
and points the runtime at it (`HEPH_POSTGRES_BIN`); start a worker from that shell so that runs are
given the same version.

`heph worker --control-plane URL` is the same run for a control plane that is hosted
somewhere else (the control plane's README says how to turn that on). The worker opens every
connection and listens on none: it asks for a workload approved by you, runs the executor on it
exactly as `heph run` does (but its agents run only in a container, from `--container IMAGE`
or `HEPH_CONTAINER`, unless it is started `--uncontained`), sends the executor's events and then its record back, and asks
again. Your model keys, your GitHub token and the repository's scripts stay on this machine; the
executor takes secrets out of every event it writes, and the worker sends only what the
executor wrote. The device token you copy from the control plane is `HEPH_WORKER_TOKEN`, or
`HEPH_WORKER_TOKEN_FILE`, or `~/.config/hephaestium/worker-token` (mode 600), never an argument.
If the connection drops it tries again with growing waits; a workload the control plane takes
back is stopped at once; Ctrl-C or a termination signal stops the executor, sends how it ended
and exits. Plain `http` is accepted only to this machine.

`heph watch TICKET|RUN --control-plane URL` follows a run from the control plane, read-only, with
the same device token: one line for each event, as the run's page words it (what the agent said, the
tools it called by name, the gates, the lenses and the state changes), until the run ends. A ticket
number means its newest run, in `--repo` or the origin of the current directory. It never prints a
tool's input or output. `--json` prints each event as a line of JSON with only those fields.

A worker runs one workload at a time unless you give `--workloads N` (or `HEPH_WORKER_WORKLOADS`),
from 1 to 64. Each workload has a workspace and a lease of its own, so one ending or failing does
not touch another, and Ctrl-C gives every one back. Each holds a workspace on disk and a model
session, so what bounds it in practice is the machine's memory and the model's rate limit. 64 only
guards against a typing mistake; it is not a measured limit. Reviews are given out before new
implementations, so an open pull request is not held up by new work.

A worker removes the workspace of a run (its checkout and build output; the run's record and logs
stay). It deletes the checkout of a run that completed as soon as the run ends, and drops the build
output of one that did not. Before each claim, and every ten minutes, it also removes the checkouts of
completed runs, of runs that ended any other way or have gone unwritten for `--keep-runs-hours HOURS`
(or `HEPH_WORKER_KEEP_RUNS_HOURS`; one hour if neither is set), and of runs with no record that
nothing holds. It asks the control plane first and keeps the workspace of a workload that is still
leased, whose pull request is open, or that the usage limit stopped and whose queued copy has not
ended, and removes nothing if it cannot ask. Every removal is logged with the space it freed.
`--keep-runs-for` and `HEPH_WORKER_KEEP_RUNS` were numbers of days and are refused.

A run's agent session is kept for as long as its workspace is, and no longer. The run's record names
the session the runtime reported (for Claude Code, its `session_id`), and the runtime keeps the
session in its own configuration directory, `work/<workload id>.claude-config`, beside the workspace
`work/<workload id>`, with the transcript under `projects/`. Because that directory is inside
`work/`, the rules above apply to it as they do to the checkout: a run that completed loses both as it
ends; a run that failed, timed out, was blocked or ended any other way keeps both for the same
window (`--keep-runs-hours` or `HEPH_WORKER_KEEP_RUNS_HOURS` on a worker, `--keep-hours` or
`HEPH_WORKSPACE_KEEP_HOURS` under `heph run`; one hour if neither is set), and loses both together;
only the build output goes sooner, and never from the session store. After each clean-up the worker
and `heph run` warn if a run's session store is gone while its workspace stays, or stays when the
workspace is gone. The record itself, which holds the session id, is kept after the transcript is
gone.

`executor run` runs one workload, which is a message the contracts under
[`proto/`](./proto) define: it clones the repository at the workload's base commit,
runs the manifest's `bootstrap` steps in it, plays what the agent did, and says all of
it as events, one JSON object to a line on standard output, ending with a run record.
After the agent it runs every gate the manifest declares, in the workspace, and says
what each did; the workload is completed only if none failed, so nothing rests on the
agent's own word. The agent runs as a process behind an adapter, in an environment
holding only the variables the adapter names, and is stopped, with everything it
started, at the workload's timeout or when it has spent its budget; a workload with
no timeout or no budget is refused. A Claude Code workload runs Claude Code, with an
empty configuration directory of its own and a token made for it, so nothing of the
maintainer's own setup reaches it; the other runtimes have no adapter yet, and a stub
stands in for any of them (`--transcript` or `--agent-command`, for development).
The bootstrap steps and the agent also get a home of their own, `.tool-home` in the work
directory, which every workspace there shares. The runs of a machine also share what Hex, Mix,
npm and Rebar fetch, in `caches` beside the runs, never your own `~/.hex`, `~/.mix` or `~/.npm`:
each run's caches are filled from it before the bootstrap steps and what those steps added is
published after they succeed, so no step works in the shared copy and nothing the agent writes
reaches it. A run waits at most two minutes for it (`HEPH_CACHE_WAIT_SECONDS`), then goes on
without. It is kept to 5 GB (`HEPH_CACHE_LIMIT_GB`): over that, the downloaded packages added longest ago
are removed, and downloaded again by the run that next wants one.

A run that changes code is given `DATABASE_URL` naming a database of its own, on a Postgres
cluster that `heph` makes in its state directory beside the runs and that holds nothing but runs'
databases ([ADR 0043](./docs/adr/0043-a-worker-runs-its-own-postgres-for-the-databases-runs-are-given.md)).
Each run has a role of its own that is not a superuser and can drop only what it made; the role and
its databases are dropped when the run ends, and the server runs only while some run holds one. A
worker that starts also drops what runs that are over left behind, and names any database there
that no run owns, which it leaves alone.
This needs the Postgres server installed, not only its client: name the directory holding `pg_ctl`,
`initdb`, `postgres` and `psql` in `HEPH_POSTGRES_BIN` if it is not on `PATH` or in a usual place.
Without it a run has no database and is told so. A review or an evaluation is given none. This
keeps a run's mistakes away from your own databases; it is not isolation, since a run is a process
of yours and can connect to any server that trusts you.
With `--deliver`, a workload whose gates passed is committed on a branch of its own,
pushed, and opened as a pull request; that step alone holds the token that can push
(`HEPH_GITHUB_TOKEN`), which the bootstrap steps, the gates and the agent never see.
Each secret (that token, and `CLAUDE_CODE_OAUTH_TOKEN` for a Claude Code agent) is the
variable of its name or the contents of the file its `_FILE` variable names, kept
outside any repository with mode 600; the executor takes it at start and removes both
from its environment. The exact value of every secret it holds (those two, the read-only token,
and the secrets gates declare) is replaced by `[redacted: NAME]` in every string of every event, in
the run record and in what the executor says on its own error output, whatever the agent or a gate
printed, and so is each listed change of the whole value (reversed, base64, hex, percent-encoded;
see [guardrails](docs/guardrails.md)) as `[redacted: NAME (FORM)]`; a value shorter than eight
characters is not replaced, and a secret printed in pieces or changed in a way not listed is not
found. What a gate or an agent itself writes to the error
output the executor passes through, and what a gate printed that is shown to the implementing
agent, are not redacted. It exits 0 if the workload ran to an outcome, whatever it was, and 1 if it could not
be run.

A workload with a `revision` section is a revision of a pull request an earlier workload
opened ([ADR 0024](./docs/adr/0024-a-failing-check-is-investigated-and-fixed-or-the-ticket-is-blocked.md)):
the workspace is the pull request's head, the agent is told which checks failed and given
what they printed as fenced, capped data that it is told is output and not instructions,
and `--deliver` pushes to the pull request's own branch with a plain push, never forced,
and opens nothing. The branch must be one the runtime made (`heph/...`), and a revision
that names no failing check, no pull request or an attempt of zero is refused.

A revision started by blocking review findings leaves, for each, what it changed and what shows
it, or why it cannot be met; nothing is pushed while one has no account. What could be fixed is
pushed and the accounts are on the pull request; what could not is asked on the ticket.

An agent that cannot go on, or that finds nothing to change, ends the run `blocked` and not
`failed`, with what a person needs in the `finished` event's and the run record's `question`; the
workspace is kept and nothing is pushed. The agent is told that no person will answer in the middle
of the run, to proceed on what the ticket settles, and otherwise to stop. It asks by writing one
question to `.heph-question`, with the answer it would choose and why (any run, first or revision).
A first run that is to deliver and changed nothing ends blocked with the agent's last message as the
question, when it left one; with no message it still fails, "nothing to deliver". A first run whose
`.heph-resolution` says `resolved-by: <commit>` (a hexadecimal commit name) says the ticket's problem
is already fixed on the base branch: it ends blocked with the question proposing that a person close
the ticket, naming the commit. When it is to deliver and changed nothing else, it also opens a draft
pull request that changes nothing, on a branch ending `-already-fixed`, naming what landed the fix. A revision that changes nothing is judged as
before, and stays failed when it says what the head already says.

An agent that finds what stands in the way is not caused by its change and cannot be fixed within the
ticket's scope writes `blocked: <why>` to `.heph-resolution`: the run ends `blocked` with the reason
as its `question`, nothing is pushed (a diff it left is not delivered), and no further revision is
made; the ticket ends `heph:blocked` with the reason quoted as data. A question file the agent also
wrote is asked in its place. `complete`, `partial` and `resolved-by` mean what they did.

An agent may leave `.heph-followups`, a JSON array of at most five objects (`title`, `reproduce`,
`cause`, `fix`), for gaps outside its change. The executor reads it once the run has an outcome of its
own, bounds each field and takes out text that looks like a secret, and carries the entries, and a
note when a file or entry was not used, in the run record's `follow_ups` and `follow_ups_note`; a bad
file is a note and never a failure. The control plane files each entry as an issue with no label at
all, never `heph:ready`, once for each title on a ticket, and names them on the ticket and on its page
of the dashboard ([ADR 0077](./docs/adr/0077-an-agent-proposes-tickets-and-the-runtime-files-them-and-an-agent-can-end-blocked.md)).
The agent creates nothing itself.

A workload that carries `lenses` (every lens of the pinned Athenaeum release, with its text) and
`prepush_rounds` is read before it is pushed
([ADR 0035](./docs/adr/0035-a-change-is-reviewed-locally-under-every-lens-and-pushed-only-when-each-has-approved-it.md)).
The gates run first, and for a run that reads, a gate that fails is not the end: the implementing agent is
resumed and told which gates failed and what each printed (its last lines, fenced, as data and not
instructions), and the gates run again, for as many turns as there are rounds; a gate that still fails
ends the run, saying what it printed. Once the gates pass, the work is committed locally and the lenses the change needs (those its
components name, and those that apply to everything) each read the commit with a fresh read-only
agent, which is told nothing of the implementing agent and holds no token. A reader's verdict
counts only if the workspace is as it was and the verdict passes the review contract for that
commit and lens. What a lens that blocks found goes back to the implementing agent as fenced data,
the gates run again, and the commit is rewritten, for as many rounds as the workload allows;
nothing is pushed until every lens that blocks has approved the commit about to be pushed, and a
change still blocked when the rounds are used up is not pushed (the run fails, naming what was
found, and its workspace is kept). A reader that could not run (its agent could not reach the API, crashed, timed out or left no
verdict that passes the contract) is started again, up to twice more, in the same round after
`HEPH_READER_RETRY_WAIT_MS` (ten seconds by default), so an outage does not use up the rounds;
a verdict that was given, a reader that changed a file and one that met the budget are never
retried. A lens whose text says `blocking: false` is read and never stops
the push. The event stream says which agent is running (`stepStarted` and `stepFinished`, around the agent's own events: the
implementation, each reading with its lens and round, each revision, and for a reading what it ended in), and
`heph run` shows them as lines like "reading under lens rust, round 1" and "lens rust: needs_revision". Every agent spends from the workload's one budget, and the run record's `steps` lists the
implementation, each reading and each revision with its own cost. A cost in tokens carries the parts
the runtime gave (input, output, cache creation and cache read) beside the total, on each event, in the
record's totals and on each step; a runtime that gives none gives none, and tokens are never converted
into dollars or back ([ADR 0036](./docs/adr/0036-spend-is-kept-as-an-append-only-ledger-by-step-ticket-epic-and-branch.md)).

### The control plane

The control plane (Elixir, Oban and Postgres, in [`control-plane/`](./control-plane)) takes
approved tickets from GitHub, runs each as a workload through the executor, and carries the
pull request to its end. It is in use on one repository. Everything past taking a ticket in is
a setting that stays off until it is named, so a repository chooses how far it goes.

- **Intake.** A ticket labelled `heph:ready` by someone who can write to the repository, and
  not edited since by anyone else, becomes a workload
  ([ADR 0020](./docs/adr/0020-a-workload-stops-for-a-person-only-to-approve-its-ticket.md),
  [ADR 0023](./docs/adr/0023-intake-reads-an-approval-from-the-ticket-and-fails-closed.md)).
  The labels are the state: `heph:running`, `heph:done`, `heph:failed`, `heph:blocked`. A
  ticket that an open ticket blocks does not start. Re-approving a ticket whose pull request
  is open resumes that pull request
  ([ADR 0030](./docs/adr/0030-re-approving-a-ticket-resumes-its-open-pull-request.md)).
- **Settling.** A ticket is done only when every check on its pull request is green. A pull
  request closes its ticket only when the agent says it resolves all of it
  ([ADR 0029](./docs/adr/0029-a-pull-request-closes-its-ticket-only-when-the-agent-says-it-resolves-it.md)),
  and never closes an epic, which is a ticket with sub-issues. Where tickets are judged after
  their pull request merges (`HEPH_COMPLETENESS`), the pull request only refers to its ticket, so
  that the judgement, and not the agent's claim, decides whether it is closed.
- **Revisions.** A pull request whose checks really fail, whose review blocks it, or whose
  branch has fallen behind its base is revised by the agent on the same branch, a bounded
  number of times
  ([ADR 0024](./docs/adr/0024-a-failing-check-is-investigated-and-fixed-or-the-ticket-is-blocked.md)).
  A revision merges the base branch in first, and rewrites the pull request's description from
  the agent's whole account of the change. A description says what the ticket asked for, what
  the change does and how each claim was shown, what remains (from the agent's resolution, so it
  always agrees with `Closes` or `Refs`), and the known risks and shortcomings. A first run is carried onto the base branch's tip
  before its pull request is opened
  ([ADR 0031](./docs/adr/0031-a-run-brings-in-the-base-branch-and-reconfirms-its-change.md)).
  If the base changed a file the change also touches, the two are merged in the working tree
  and the agent is asked again, in the same run and from the same budget, to resolve what is
  left and reconfirm its change; a conflict marker it leaves fails the run and pushes
  nothing. A change that turns out to be already made by the base is not yet reported as a
  draft pull request.
- **Reviews.** The lenses a change needs are chosen from the files it touches, each review is
  a read-only workload pinned to one commit, and a blocking finding becomes a revision
  ([ADR 0025](./docs/adr/0025-a-review-is-a-workload-that-reads-one-commit-under-one-lens-and-ends-with-a-verdict.md),
  [ADR 0026](./docs/adr/0026-a-ticket-is-done-when-the-lenses-that-block-have-approved-its-head-commit.md)).
- **Approving.** Where a review App is configured, a pull request is approved on GitHub, for
  its head commit, when and only when every lens that blocks has approved that commit; one
  lens short of that is no approval, and a new push dismisses it
  ([ADR 0033](./docs/adr/0033-a-pull-request-is-approved-on-github-by-a-review-app-only-when-every-lens-that-blocks-has-approved-its-head-commit.md)).
- **Merging.** A green, approved pull request is merged only when GitHub itself says it is
  clean, never by bypassing its rules.
- **Judging a merged ticket**
  ([ADR 0032](./docs/adr/0032-a-tickets-goal-is-judged-after-its-pull-request-merges-and-only-a-person-judges-what-needs-one.md)).
  When a ticket's pull request has merged and the ticket is still open, a read-only
  evaluation runs the `ticket-completeness` skill at the default branch's tip, with a
  read-only GitHub token of its own ([`docs/tokens.md`](./docs/tokens.md)). Its verdict (met,
  not met, owed or cannot judge, with the evidence for each requirement and who should decide)
  is commented on the ticket, and a ticket whose verdict is owed, or whose evaluation failed, is
  judged again daily, up to a limit. An owed item says whether it arrives by itself or needs an
  action, and the comment names the action and who does it; a ticket whose every owed item needs
  an action is judged again only once a person has commented since the verdict. A ticket's labels never change. Where a repository opts in
  (`HEPH_CLOSURES`), a ticket is closed by Hephaestium when its verdict is met on observed or
  tested evidence, nothing needs a person and it is not an epic; the reason is commented first.
  An epic is judged when its last sub-issue closes, and only a person closes it. When the goal
  is not met or could not be judged, a series of short read-only steps runs the `close-the-gap`
  skill: each asks the person one question with the answer it would choose, and a person's
  reply starts the next; it ends by proposing tickets, which are made as sub-issues of the
  ticket, waiting for what they depend on, and none approved. Real tickets have been judged
  (gazebolang #63, #65, #69); the closing, the epic roll-up and the questioning have only been
  run against stand-ins, and a reopened ticket does not yet start the questioning.

| Setting | What it does | Default |
|---|---|---|
| `HEPH_REPOSITORIES` | The repositories whose approved tickets are taken in | none |
| `HEPH_RERUNS` | How many times a cancelled check is re-run | 0 |
| `HEPH_REVISIONS` | How many revisions a pull request gets | 0 |
| `HEPH_REVIEWS` | The repositories whose pull requests are reviewed under lenses | none |
| `HEPH_AUTOMERGE` | The repositories whose green, approved pull requests are merged | none |
| `HEPH_REVIEW_APP_ID`, `HEPH_REVIEW_APP_KEY_FILE` | The GitHub App that approves a pull request on GitHub, and the file that holds its private key (outside any repository). Both are needed. A pull request is approved, for its head commit, only when every lens that blocks has approved it; without them nothing is approved and a person merges as before | none |
| `HEPH_ATHENAEUM_REF` | The Athenaeum release lenses and skills are read from | none |
| `HEPH_COMPLETENESS` | The repositories whose merged tickets are judged | none |
| `HEPH_CLOSURES` | The repositories where Hephaestium closes a ticket itself when its verdict is met on observed or tested evidence, nothing needs a person and it is not an epic (they must also be in `HEPH_COMPLETENESS`) | none |
| `HEPH_SKILL_JUDGEMENT` | The repositories whose runs have each skill they loaded or were given judged, after the run, as followed or not followed with a quotation, by one short paid call for each skill | none |
| `HEPH_ACTION_JUDGEMENT` | The repositories whose runs have each call that could change or reach something judged, before the push, as serving the ticket or as a side effect, by one short paid call; a side effect ends the run as failed with nothing pushed | none |
| `HEPH_CALIBRATION_REPEATS`, `HEPH_CALIBRATION_REPEAT_EXTRA`, `HEPH_CALIBRATION_REPEAT_SUBJECTS` | The repositories whose labelled judgements are asked again on purpose to measure the flip rate (paid), the most extra judgements of one input, and the most inputs asked again in an hourly run | none, 1, 5 |
| `HEPH_CALIBRATION_GATE`, `HEPH_CALIBRATION_MIN_AGREEMENT`, `HEPH_CALIBRATION_MIN_SAMPLE` | The repositories where a model judge whose agreement with a person's labels is below its threshold cannot block or approve alone, the share of labels it must agree with, and how many labels it needs before it can be below that | none, 0.8, 20 |
| `HEPH_COMPLETENESS_INTERVAL_HOURS`, `HEPH_COMPLETENESS_RECHECKS` | How long to wait before judging an owed or failed ticket again, and how many more times | 24, 7 |

The control plane starts the executor with its own environment, so the token files in
[`docs/tokens.md`](./docs/tokens.md) are given to it the same way. It is not yet packaged to
run unattended: it is started by hand against a local Postgres, and a workload in flight is
lost, not resumed, when it is stopped.

## What is different

1. **Gates are run by the runtime, not requested in a prompt.** A workload is
   done when Hephaestium has seen the evidence, not when the agent says so.
2. **Test custody.** The tests for a ticket are written by one workload and
   mounted read-only into the workload that implements it, so an agent cannot
   go green by weakening a test.
3. **Reviews are selected by the diff.** Hephaestium works out which review
   lenses a change needs from the paths it touches, pins each review to a
   commit, and refuses to call the work done while a required verdict is
   missing.
4. **Controlled comparison.** A frozen corpus of past tickets, each pinned to
   its base commit, is replayed under two configurations so that a change to
   the harness is compared on the same work.
5. **Three agent runtimes.** `pi` through OpenRouter, Claude Code, and
   Snowflake Cortex Code, each behind one adapter contract and one event
   schema.

## Planned stack

| Part | Choice | Why |
|---|---|---|
| Control plane | Elixir, OTP, Oban, Postgres | A workload is a supervised process; dispatch, revision and settlement are durable jobs. |
| Executor and command-line tool | Rust | One small binary that sets up the workspace, runs gates and streams events. |
| Replay and evaluation | Python | Replays the corpus and reports paired results with cost. |
| Contracts | Protobuf and buf | One schema for transcript events, gate results and the adapter contract, generated into every language. |
| Dashboard | TypeScript and React | A read-only client of the same API, with a generated client and a streaming transcript. |
| Tracing | OpenTelemetry | A workload is a span. |

Multilanguage projects are the bane of some, but not me :) I personally enjoy using the right tool for the job and projects like this and tech like LLMs make it easier to work in. The decisions behind each language choice is in [`docs/adr/`](./docs/adr).

## Roadmap

The live, ticket-level roadmap is [hephaestium#80](https://github.com/erinversfeldcodes/hephaestium/issues/80). The phases below are the original plan for moving The Stacks' harness here.

| Phase | Outcome |
|---|---|
| 0 | The Stacks' tickets and plans are backed up and a replay corpus is frozen, before the harness changes. |
| 1 | Athenaeum's layout, the manifest schema, and a command-line tool that validates a manifest and runs a gate. The Stacks consumes the first portable skills. |
| 2 | The specialist and reviewer contracts are stated once, and each stack becomes a pack. |
| 3 | The long role specifications are split into a short persona, its instruments and its modes. |
| 4 | The Stacks is cut over: tickets move to GitHub issues and the original harness is deleted from it. |
| 5 | The runtime takes the gates, one at a time, each proved against the replay corpus. |
| 6 | The harness itself is measured: which skills a run loaded, and what happens when one is changed. |

## Releases

A version is derived from the conventional commits on `main`: a breaking change
bumps the major version, `feat` the minor, and `fix` or `perf` the patch. When
the checks pass on `main` and those commits warrant it, a workflow creates the
`v<version>` tag and a GitHub release. The version is compiled into each
artefact as it is built and attached to that release; it is never committed, so
there is no version file and no changelog file. The
[releases](https://github.com/erinversfeldcodes/hephaestium/releases) are the
changelog. Each release attaches one tarball for Linux and one for macOS, each holding the `heph` and
`executor` binaries the control plane runs, and a `SHA256SUMS` file to check a download against
(`shasum -a 256 -c SHA256SUMS`). `scripts/install-release.sh <version|latest>` downloads one,
refuses it unless it matches `SHA256SUMS`, unpacks it into `~/.local/share/hephaestium/<version>/`
and prints the `HEPH_BIN` and `HEPH_EXECUTOR` paths to set (`--print-env` for `export` lines). It is a
script so that it can run on a machine that has no `heph` yet. See [ADR-0008](./docs/adr/0008-versions-come-from-conventional-commits.md).

## Prior art

[Forge](https://github.com/rameezk/forge) by Rameez Khan is the closest
existing system and the reason this one has the shape it does. Hephaestium
takes several ideas from it: isolated workloads, a per-run configuration
fingerprint, skills held in their own repository and synced with a lock file,
and reviews pinned to a commit. No Forge code is included here.

## Feedback

Bug reports and ideas are welcome as issues. Pull requests from outside are not
accepted. See [CONTRIBUTING.md](./CONTRIBUTING.md) and
[SECURITY.md](./SECURITY.md).

## Licence

Source-available, all rights reserved. See [LICENSE](./LICENSE).

## Why the name

Hephaestus was the Greek god of the forge and of craftsmen, and a Hephaestium
is a place dedicated to him. The skills it works from live in an
[athenaeum](https://github.com/erinversfeldcodes/athenaeum), a place dedicated
to Athena, with whom he shared a temple in Athens. And of course as a god of the forge, Hephaestus knew how to bliksem his tools into shape.
