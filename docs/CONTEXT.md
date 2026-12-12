# Context

Shared language for Hephaestium and Athenaeum. Use these words, with these
meanings, in code, documents, tickets and reviews.

## Language

**Hephaestium**:
The runtime: the code that reads tickets, creates workspaces, runs workloads,
runs gates, fans out reviews and keeps the record.

**Athenaeum**:
The content the runtime works from: skills, contracts and packs. It holds no
code. A managed repository pins one revision of it.

**Harness**:
Everything around a model that makes it do reliable work: the skills and
contracts in Athenaeum together with the enforcement in Hephaestium.
_Avoid_: using "harness" for `pi`, Claude Code or Cortex Code. Those are agent
runtimes.

**Agent runtime**:
The program that runs the model loop inside a workload: `pi`, Claude Code or
Cortex Code. Hephaestium reaches each through an adapter that normalises its
events to one schema.
_Avoid_: harness, agent CLI

**Provider**:
Where an agent runtime's model is served from, and how its use is paid for:
OpenRouter billed per generation, an Anthropic subscription, or a Snowflake
account. Which runtimes work with which providers is an explicit table, not an
assumption.
_Avoid_: backend, vendor

**Managed repository**:
A repository Hephaestium runs workloads against. It carries a manifest and a
lock.
_Avoid_: target repo, client repo

**Manifest**:
The file in which a managed repository describes itself: its components, its
gates, how to bootstrap a workspace, where its documents live, and its review
policy. Product facts live here or in the repository's own documents, never in
Athenaeum.

**Lock**:
The file in a managed repository that pins the Athenaeum revision it uses.

**Component**:
One buildable part of a managed repository, with a root, the paths that belong
to it, its pack, and its test and lint commands.

**Skill**:
One instruction file that teaches an agent one method. Small enough that a run
either loaded it or did not.
_Avoid_: prompt, role file

**Pack**:
The content that is true for any repository in one language or framework, such
as Elixir or Postgres, or for one cross-cutting concern, such as privacy.

**Contract**:
The fixed shape of something that crosses a boundary: a specialist's
completion report, a reviewer's verdict, a finding, a gate result.

**Ticket**:
A unit of buildable work, held as a GitHub issue with dependencies.
_Avoid_: issue file, task

**Epic**:
A parent ticket whose child tickets are delivered each on its own pull request
by default, or together on one integration branch where the repository or the
epic's label says so. A ticket is an epic when the tracker records sub-issues
under it. Where Hephaestium judges an epic complete it is a judgement and a
person may overrule it.
_Avoid_: campaign, wave

**Workload**:
One isolated run of an agent runtime against one ticket or one review, created
and torn down as a unit.
_Avoid_: job, session

**Workspace**:
The checkout a workload works in, created by Hephaestium and bootstrapped by
the command the manifest names. Goal documents are in it because they are
committed to the repository; nothing is mounted into it from the machine.
_Avoid_: worktree, sandbox

**Run record**:
What Hephaestium keeps about a workload: its transcript, the skills it loaded,
its gate results, its cost, and the configuration it ran under.

**Gate**:
A command the manifest declares, run by Hephaestium, that returns a structured
result. A gate either passed, failed, or was skipped for a reason the manifest
allows.
_Avoid_: check (for the GitHub status), hook

**Red-first check**:
The gate that runs a ticket's new tests before any implementation exists and
requires them to fail on an assertion, not on a compile error.

**Test custody**:
The rule that the tests for a ticket are written by one workload and mounted
read-only into the workload that implements it.

**Lens**:
One reviewer's point of view, with its own checks, applied to a diff at a
pinned commit: a stack lens, or the contract, privacy, system, test-truth,
design or UX lens. A lens declares whether its verdict blocks.
_Avoid_: reviewer agent

**Verdict**:
What a lens returns: `APPROVED`, `NEEDS_REVISION` or `FAILED`, with findings.

**Finding**:
One thing a lens reports, carrying its lens, a severity, whether it blocks, and
its evidence.

**Steward**:
The persona that judges design: its values, its evidence standard and its
severity registers. Its methods are separate skills.
_Avoid_: staff engineer

**Evidence**:
What backs a claim: a named test, a command and its output, an observed result,
or a link to a run record. A regular expression matching a line of text is not
evidence. A judgement also carries a quotation of what it read, which supports
the call and is not itself the proof of it.

**Replay corpus**:
A frozen set of past tickets, each pinned to its base commit with the tests
that proved it, replayed to compare two configurations on the same work.

**Arm**:
One way of running a replay: a release of the executor, a model, or one skill.
Two arms in one comparison differ in one thing, so that a difference has one
cause.

**Maintainer**:
A person with write access to a managed repository, and so the only kind of
person Hephaestium takes direction from.

**Judge**, **judgement**:
A model reading a thing and returning a call on it: a lens on a diff, a
completeness evaluation of a ticket, whether a skill was followed, whether a
call served the ticket. A judgement is a call, a quotation and the model and
release that made it; it is not a person's decision. "Evaluation" and
"completeness" name the one judgement of whether a ticket's goal was met.
_Avoid_: "a person judges" for anything a person decides: say decides

**Calibration**:
The measure of how often a judge agrees with a person's labels. A judge whose
agreement is below its threshold, once it has enough labels, cannot block or
approve alone.

**Observation**:
A named, read-only command a person defined on a machine for a repository, which
a run may make to see a live system. A run is never given a connection.

**Reach**, **reached**:
What a run's agent may touch beyond its workspace, each off until a person
lists the repository: subagents, search, the hosts a page may be fetched from,
and observations. _Reach_ is the permission, set before the run. _Reached_ is
what the run's record says it did reach.

**Layer**:
One of the seven kinds of guardrail: the inputs a run is given, its tools, its
filesystem and processes, its network, its secrets, its output, and the merge
that follows. Each is stated with what it does not stop.

**Refused**:
An action the executor knows was refused, with its layer, kept on the run's
record. The count is a floor: it is what the executor knew, not everything the
agent's runtime denied.

**Paths it may change**:
The list a ticket names, as bullets under that heading in its text, of the files its
change may touch. It is read once when the workload is made. A push that touches a
file outside it is refused, and a ticket whose list could share a file with a
running ticket's waits for it. A ticket with no list is not limited.
_Avoid_: "allowlist", "scope" for the list

**Aim**:
A figure a ticket may state under the heading "Aim" in its text: a direction (down, up, at most or at least a value), where the figure is read from (a named check's printed output, or a file of the repository) and the pattern that picks it out. Settle reads it before (the base's last run of the check) and after (the pull request's) and says on the pull request whether it moved as intended, did not move, or could not be read. A figure that could not be read is never taken for a move. A ticket with no aim is not looked at.
_Avoid_: "goal" (a ticket's goal is what the completeness judgement reads), "metric"

**Delivery**:
Getting a ticket's change to its repository's default branch: the push and the
pull request (the executor's step of that name), and, for an epic, per child or
on an integration branch. The delivery objective of the service levels is the
share of runs that ended in a change.

**Integration**, **assembly**:
An epic is delivered _on an integration branch_ when its children's pull
requests go to `epic/<number>`. The _assembly_ is the one workload, run with no
agent, that makes that branch ready for the single pull request of the whole.

**Stack**:
The services a repository's manifest says to start in order to prove a change by
using it, and how to reach and stop them. It is a gate. It is not a language
pack.

**Journey**:
The one path through a started stack that the manifest names, which leaves
evidence the run keeps.

**Alert**:
A condition that is true or not at a moment, evaluated from stored data or
probed from outside, with a runbook, and told to a person once a day while it
stays true. A budget of the service levels is told once for its window.

**Trace**:
A ticket's life as one tree of spans built from stored data: its approvals,
runs, pushes and pull requests. It exists for every ticket whether or not spans
are exported.
