# The control plane

The Elixir part of Hephaestium. It keeps the record of every workload: what a
workload was told, and the events the executor said happened, in order, in
Postgres. It will find the tickets to run, start the executor on them and settle
them; the decisions are in [ADR 0022](../docs/adr/0022-the-control-plane-keeps-a-workloads-events-in-postgres-and-enforces-the-stream-rules-itself.md)
and the design in [the walking skeleton](../docs/design/walking-skeleton.md).

## What it has so far

- `ControlPlane.Workloads.create/1` keeps a workload, given as the contract's JSON
  mapping, queued.
- `ControlPlane.Events.append/2` keeps the next event of a workload's stream, and
  refuses one that repeats a sequence, leaves a gap, goes back in time, comes
  after `finished`, or belongs to another workload, with the rule it breaks. The
  state of the workload follows its events and ends with the outcome.
- Events are append-only: the database refuses to change or delete one.
- Postgres cannot keep a NUL byte in text or in jsonb, so each in an event, a run record or a
  failure reason is replaced by U+FFFD (`ControlPlane.Clean`), and nothing raises. An event is not
  refused for it, because that would leave a gap in the stream; the raw line stays in the run's
  own `events.jsonl`.
- `ControlPlane.Runner.enqueue/1` puts a workload on the queue, once, and an Oban job
  (`ControlPlane.Jobs.RunWorkload`) runs it: it starts the executor as a child
  process, keeps every line the executor writes as an event as it comes, and ends
  the workload from how the executor ends. A stream that breaks a rule, or a line
  that is not an event, ends the workload as failed and stops the executor; so does
  an executor that says nothing for too long (`silence_limit_ms`). Oban retries
  starting the executor, never the work inside it. `ControlPlane.Runner.cancel/1`
  tells a running executor to stop, which it answers by ending the workload as
  cancelled.
- `ControlPlane.Intake.run/1` finds the tickets a maintainer has approved and starts
  a workload for each, as [ADR 0023](../docs/adr/0023-intake-reads-an-approval-from-the-ticket-and-fails-closed.md)
  says: the label `heph:ready`, applied by someone with write access, standing only
  while no one without write access has edited the ticket since. Anything GitHub or
  `heph` cannot say is not an approval. An Oban job (`ControlPlane.Jobs.Intake`)
  runs it every minute for each repository in `HEPH_REPOSITORIES`.
- `ControlPlane.Tickets` moves a ticket's labels as its workload progresses: when
  the executor starts, `heph:running` is added and `heph:ready` (the approval, now
  spent) is removed; when it ends, the label that says how is left (`heph:failed` for
  a failure or a timeout, `heph:blocked` for a blocked one, none for a cancelled
  one) and a comment says what happened, with the reason, the question for a
  blocked one (the agent's own words, quoted as data in a fenced block like its account), the
  pull request and what it cost. A run ends blocked when its agent asked a question, when a
  first run changed nothing and left an account, and when it says the base already fixes the
  ticket and proposes a person close it; the ticket then waits for `heph:ready` again. A completed workload's ticket keeps
  `heph:running` until its pull request is green, which is the next piece. A label
  or comment that cannot be written never changes how a workload ended. The labels
  and comments are written with `gh`, so its login must be able to write issues.
- `ControlPlane.Settle`, run every minute by `ControlPlane.Jobs.SettleTickets`, makes
  done mean green: a ticket whose workload completed is settled only once its pull
  request's required checks are. It reads the pull request, the checks the base
  branch's ruleset requires, and the check runs on the head commit. Every check on the
  commit counts, required or not, and the required ones must have appeared. All green (or
  skipped): `heph:done`, which means the pull request is ready for a person's decision:
  its checks are green and any reviews approved it. It does not mean the ticket's goal is
  verified, and the comment says so, and says when no review was asked for. Any failed, cancelled or timed out: `heph:failed`, naming
  them, without waiting for the rest. Merged: done. Closed unmerged: the running
  label goes and a comment says so. A check still running or not yet seen, no
  checks at all, or GitHub unable to say waits and writes nothing. Only the newest
  run of a check counts, since a cancelled duplicate run leaves a failed run of
  the same name behind. A ticket is marked settled (`settled_at`) only once its
  labels and comment were written. Only the first 100 check runs are read.
- Re-running cancelled checks is off by default. `HEPH_RERUNS=N` lets settle re-run a
  required check whose newest run was cancelled, at most N times per check, before
  calling the ticket failed; the count is kept on the workload (`reruns`). Only
  `cancelled` is re-run: `failure` and `timed_out` are real results, and a real failure
  beside a cancelled check fails at once without spending a re-run. A cancelled run
  that a newer run replaced, or a check the ruleset does not require, is not re-run.
  A re-run GitHub refuses waits and is not counted. The final failure comment says
  the check was re-run. A check whose job reached its own time limit is re-run once (when
  `HEPH_RERUNS` is above zero, however many it allows) before any revision, and a second timeout ends the ticket
  `heph:blocked` ([ADR 0073](../docs/adr/0073-a-failure-the-change-did-not-cause-is-handed-to-a-person-and-not-revised.md)):
  one the host cancelled with an annotation that says so, or one it reports as failed whose job
  ran ten minutes or more and whose log ends `##[error]The operation was canceled.`. With
  `HEPH_RERUNS` at zero a timeout is revised as any failure. Also not revised: checks that are
  red on the base branch too, a head a revision left where it was, and checks whose own output
  reports the machine ran out of memory, rebooted or lost its runner; each ends the ticket
  `heph:blocked` with the reason. A pull request handed to a person while behind its base has the
  base brought in first, with no revision counted, unless a required check failed; a failure
  comment says which failed checks are required and which are not.
- Gates left to CI ([ADR 0028](../docs/adr/0028-a-gate-the-workspace-cannot-run-is-left-to-the-ci-check-that-exercises-it.md)).
  When the executor could not run a gate in the workspace and the repository names a
  `ci_check` for it, the run record says so, and settle adds that check to the ones
  that must have appeared and passed on the head commit. It is judged like any check
  (a failure is revised or fails the ticket). If it has not appeared once every other
  check is done and twenty minutes have passed since the workload ended, the ticket
  fails and the comment names the gate and the check, instead of waiting for ever. A
  done ticket's comment lists what was left to CI.
- Revision on red ([ADR 0024](../docs/adr/0024-a-failing-check-is-investigated-and-fixed-or-the-ticket-is-blocked.md))
  is off by default. `HEPH_REVISIONS=N` lets settle, when a pull request's required
  checks really fail (`failure` or `timed_out`, never `cancelled`), start a revision
  instead of failing the ticket, at most N times per pull request. A revision is the
  stored workload again with a new id, `parent_id` set to the workload it revises, its
  base commit moved to the pull request's head, and a `revision` section: the pull
  request, its branch, the attempt, and for each failing check its name, result and an
  excerpt (the check's title and summary and the tail of its job's log, colour codes
  removed, cut to 8,000 bytes). The first workload is marked settled and the revision
  kept and queued in one transaction, so a revision starts once. The ticket's labels do
  not change and a comment says revision k of N has started. A pull request that is not
  on a `heph/` branch of the same repository is never revised. When no revisions are
  left, the ticket is labelled `heph:failed` and the comment says what each revision
  did. Nor is
  another revision made when one meets the same error it was made for: the same check failing
  with the same output, numbers, times and colour codes aside, or a review raising the same
  finding after it. The ticket is labelled `heph:failed` and a person is asked; approving the
  ticket again allows a fresh try. When a revision ends, its comment carries the agent's last message, as the
  agent's account of what it found and did (or says it gave none): cleaned of control
  characters, cut at 2,000 characters, and in a fenced block its own text cannot end,
  so a mention or a command in it does nothing. So does the comment of a first run that
  ended without a pull request (it failed, timed out or was cancelled): what its agent
  learned is what the person who approved the ticket needs to act on. A revision that
  changed nothing but said why is still `heph:failed`: the ticket's goal (a change with green checks) was
  not met, and `heph:blocked` is for a workload that stopped to ask a person
  something (ADR 0020). Nothing in the control plane merges a pull request.
- Merging a green pull request is off by default and chosen per repository:
  `HEPH_AUTOMERGE=owner/name,owner/name`. For a listed repository, when every check
  on the head commit is green (see above) and the pull request is open, settle merges
  it, squashed and pinned to the head it judged. It is never a bypass: it merges only
  when GitHub reports the pull request as `clean`, which it does only when the
  repository's own rules are met (a required review, a branch up to date), because an
  account that may bypass those rules would otherwise merge a blocked pull request
  through the API without anyone saying so. A pull request that is blocked, behind,
  conflicting, unstable or a draft, one that is not a same-repository `heph/` branch,
  and one whose merge GitHub refuses are left for a person, and the ticket says why
  (`Not merged: ...`). A state GitHub has not worked out yet, and a merge that failed
  for a reason that may pass, wait for the next pass. It is attempted once per ticket.
- The spend ledger
  ([ADR 0036](../docs/adr/0036-spend-is-kept-as-an-append-only-ledger-by-step-ticket-epic-and-branch.md)).
  When a workload's record is kept, one row for each cost-bearing step is written to
  `spend_entries`: the step (the record's `steps`, or 0 for a workload that lists none), its kind,
  lens and round, the unit, the source and the amount, the parts of a token amount when the
  runtime gave them, and the repository, ticket, epic (the ticket's parent when the workload was
  built), pull request and branch. A unit is kept as it was said and never converted. A record
  kept twice counts once. The table only grows: the database refuses an update, a delete or a
  truncate. A ledger that could not be written does not fail keeping the record; when the control
  plane starts, every workload that has a record and no rows is written (that is also how the
  history before the ledger comes in).
- Reading the ledger
  ([ADR 0036](../docs/adr/0036-spend-is-kept-as-an-append-only-ledger-by-step-ticket-epic-and-branch.md)).
  `ControlPlane.Spend` rolls it up by ticket (its totals, and what each kind of step spent), by
  epic (its tickets, most spent first), by branch and by UTC day, each unit on its own and never
  added to another. `mix spend --ticket N`, `--epic N`, `--branch NAME` or `--days N` prints them
  (`--repo owner/name`, or the one repository configured). A ticket's status comment says what the
  ticket has spent so far over all its workloads and by kind of step, including the run it reports,
  and for a ticket under an epic, what the epic has spent over its tickets.
- Reading a change before it is pushed
  ([ADR 0035](../docs/adr/0035-a-change-is-reviewed-locally-under-every-lens-and-pushed-only-when-each-has-approved-it.md)).
  For a repository whose reviews are asked for (below), a first run's workload and every
  revision's carry every lens of the pinned release that has one, with its text, and
  `prepushRounds`: `HEPH_PREPUSH_ROUNDS` (a whole number, two if it is not set, 0 to read
  nothing). The executor reads its own change under the lenses the change needs and pushes
  only when each that blocks has approved it. The library is read once for a release and kept,
  and one that cannot be read means no workload is built until it can be, as with reviews. A
  review of the pushed commit never carries them, nor anything of what the first round found.
  When a run listed its agents, the ticket's comment says what the implementation, the reading
  and the fixing each spent, units kept apart.
- Each workload says what ran it. The control plane keeps, on the workload it makes, the commit
  its image was built from (`HEPH_BUILD_COMMIT`, set from the `HEPHAESTIUM_COMMIT` build argument, with when it was made in `HEPH_BUILD_COMMIT_TIME` from `HEPHAESTIUM_COMMIT_TIME`)
  and, for a review, an evaluation or a gap step, the Athenaeum release it read at that moment.
  The executor's run record carries the release it was built with (tag and commit), the commit
  it was built from, the skills it loaded and the lenses it read under. `GET /api/workloads/:id`
  and each workload of `GET /api/tickets/:owner/:name/:number` serve both as `provenance`; a part
  a workload was kept without is `{"known": false}`, never read from today's setting, so a ticket
  whose runs differ is seen by comparing the runs' own.
- Asking for reviews is off by default and chosen per repository:
  `HEPH_REVIEWS=owner/name,...`, with `HEPH_ATHENAEUM_REF=v0.17.0` naming the
  Athenaeum release the lenses are read from (an operator's choice, never anything a
  pull request can change; without it reviews are not asked for and the ticket waits).
  For a listed repository, when every check on a pull request's head commit is green,
  settle reads the pull request's changed files and its manifest at that commit,
  asks `heph lenses` which lenses the change needs, and keeps and queues a review
  workload (ADR 0025) for each lens that has none yet at this head. A review is
  asked for once per pull request, head commit and lens; a new head is a new review.
  A lens whose text is not in the release is reported, not skipped silently. If the
  lenses cannot be worked out, the ticket waits. A review leaves the ticket alone.
  What the verdicts at the pull request's head commit say decides what happens next
  (ADR 0026), in this order: a lens that blocks and found something that blocks starts
  a revision told each blocking finding, from the same budget as a failing check
  (`HEPH_REVISIONS`); with none left, or off, the ticket is `heph:failed` and says what
  was found; a lens that could not review (its run did not end well, it left no
  verdict, or its text is not in the release) fails the ticket, and is never an
  approval; a review still running makes the ticket wait; and when every lens that
  blocks approved, the ticket is labelled `heph:done` and says what each lens said, and
  what no lens looked at. A lens whose own
  text says `blocking: false` is advisory: it is waited for and reported and never
  stops the change. A verdict for another head commit never counts. Merging, when
  it is on, happens only after that, and only when GitHub says `clean`.
- Lenses that apply to every change ([#135](https://github.com/erinversfeldcodes/hephaestium/issues/135)).
  A component names one pack, so a lens about the change itself (`spec`: does it do what
  its ticket asked) or about the system it runs in (`system`: a bound moved without a
  measurement) cannot be chosen by a path. A lens whose front matter says
  `applies: always` is asked for on every change that is reviewed, beside the ones the
  diff selected, once each, and is reviewed, deduplicated, assessed and counted like any
  other. The control plane lists the packs of the pinned release (`HEPH_ATHENAEUM_REF`)
  and reads each lens to find the flag, so a listing or a lens it cannot read means
  nothing is asked for until it can be. A change with no changed files asks for nothing,
  and a pack directory with no `review.md` is ignored. The flag counts only in the front
  matter.
- Restart recovery ([#133](https://github.com/erinversfeldcodes/hephaestium/issues/133)).
  When the control plane starts, every workload that this control plane ran itself (not a
  worker's, which holds its own lease) that was `preparing`, `running` or `gating` and last
  updated before this start is put back on the queue when its checkout is still there, its
  delivery had not begun and it has not been put back `max_requeues` times; it then goes on
  from its checkout, its events numbered after the lost run's. One that cannot be put back
  is failed, saying why (the run was lost, it may have pushed, or it was put back too
  often), and its ticket is told as for any failed workload (a lost review is written on its
  pull request as "could not review"). A workload updated after the start is left alone, and
  so is a `queued` one, whose job is still in the queue. A workload that is failed is not
  re-run: re-approve the ticket, or resume its pull request. The jobs in the
  `workloads` queue that an earlier control plane left `executing` are cancelled in the same
  step, since nothing else would end them; a job started since this start, or still waiting,
  is left alone. It is a setting, `recover_on_start`, on unless set false, and off in the
  test suite.
- Resume ([ADR 0030](../docs/adr/0030-re-approving-a-ticket-resumes-its-open-pull-request.md)).
  When a maintainer labels a ticket `heph:ready` again and its pull request is open and a
  `heph/` branch of the repository, intake resumes that pull request instead of starting
  a workload: the workload that completed with it is unsettled again, so settling looks at
  it as it is now; the ticket's state labels become `heph:running` and a comment says who
  resumed it. A resume grants a fresh `HEPH_REVISIONS`, counted from the attempt the pull
  request had reached. An approval resumes once. A merged or closed pull request, one the
  runtime did not make, and one GitHub cannot be asked about are skipped with the reason.
- Already fixed. A run that finds the base branch already holds what the ticket asks pushes an
  empty commit to a branch ending `-already-fixed` and opens a draft pull request naming the
  commit (and the pull request that landed it, when the host knows one) and what the run checked.
  It ends blocked and asks a person; the draft only refers to the ticket and is never merged.
- Start again. A person with write access labels a ticket `heph:restart` to have it started
  from the base as it is now: the ticket's open pull request is closed once, with a comment
  saying who asked, its branch is left, queued work is cancelled and one new implementation is
  queued on a branch ending `-restart-<n>`, carrying no earlier change. It is never done by
  itself, and not while a run of the ticket is under way.
- On the pull request ([#127](https://github.com/erinversfeldcodes/hephaestium/issues/127)).
  When a review ends, one comment on the pull request says which lens read which commit,
  its verdict, and each finding with its severity, whether it blocks, where it is
  (`path:line`), its evidence and what to revise; a review that could not run, or left
  no verdict, says that, and that it is no approval. When a revision ends, its account
  is written there as well as on the ticket. Comments only: nothing is submitted as a
  GitHub review, an approval or a request for changes, because the repository's approval
  is for a person. What an agent wrote is in a fenced block it cannot end, cleaned and
  cut; the verdict word, severity, lens name, commit and pull request number are
  checked before they are repeated. Each is written once (`reported_at` is claimed
  before the write and given back if it fails), and a write that fails is logged and
  never changes how a workload ended.

## Running it

A workload may run for an hour. `HEPH_WORKLOAD_TIMEOUT` sets another limit, in seconds, from 60 to
14400. It applies to workloads made from then on; a revision keeps the limit of the run it revises.

It needs Elixir 1.19 and Postgres. The tests make a database of their own,
`hephaestium_test`, on the local server, and touch nothing else.

```
cd control-plane
mix deps.get
mix test
```

Tests that run at the same time (two workspaces, two agents) need databases of their own, because
one test truncates tables: `MIX_TEST_PARTITION=2 mix test` uses `hephaestium_test2`, made and
migrated by the `test` alias.

The executor that is run is `HEPH_EXECUTOR` (the one called `executor` on the path
if it is not set), and each run keeps its files, as `heph run` does, under
`HEPH_RUNS_DIR` (`$XDG_STATE_HOME/hephaestium/runs`, else `~/.local/state/hephaestium/runs`,
if it is not set). A run's checkout (`work/`) is deleted when the run completes, and a run that did
not complete keeps its checkout for `HEPH_WORKSPACE_KEEP_HOURS` hours (72 if it is not set) and
is swept hourly after that; the workload, events, log and record of every run are kept. A run is not
started when the disk the runs are kept on has less than `HEPH_MIN_FREE_MB` megabytes free (10240 if
it is not set; 0 turns the check off): the workload stays queued, a warning in the log says why, and
it is looked at again five minutes later.

Intake takes in the tickets of the repositories in `HEPH_REPOSITORIES` (a comma
separated list of `owner/name`; none if it is not set). It reads GitHub with `gh`
(`HEPH_GH` if it is not the one on the path) and builds workloads with `heph`
(`HEPH_BIN`); neither is given a token by the control plane, and `gh` uses its own
login. A repository named there has its approved tickets run for real, with
delivery.

In the tests, `gh`, `heph` and the executor are refused unless a test stands in for
them with a program made in the temporary directory (`ControlPlane.Programs`),
because a test that ran the real ones would act on a real repository.

`DATABASE_URL` (for example `ecto://user:password@host/database`) says where the
database is when it is not the local default.

`HEPH_PG_SOCKET_DIR` (for example `/tmp`) makes the control plane, and the tests, connect
through the Unix socket in that directory instead of TCP. Set it when another project's
script on the same machine stops every process that holds a TCP connection to Postgres on
port 5432 (thestacks' `scripts/test-elixir.sh` does, and stopped the control plane six
times in a day): a socket connection is not one. Postgres shows it by a connection with no
client address in `pg_stat_activity`.

## Limits and trouble

A run that Claude's usage limit refused ends `limited`, not failed. The same work is queued again
as a workload of its own, and the worker that ran it claims nothing until the limit resets, or for
fifteen minutes at a time where the runtime did not say when that is. There is no fallback model or
provider.

While the database is struggling (a connection that cannot be had in time, a statement cancelled
for time, too many connections) intake starts nothing and a claim is answered 503. The wait begins
at ten seconds (four times the slowest start of the production database's compute that Neon has
recorded), doubles with each wait that runs out and meets the failure again, to ten minutes, and
ends at the first settle pass that gets through. When it ends, the log says how long the database
struggled, in how many waits, and what began it: the ten minutes is unmeasured and is to be set
from those lines.

A run whose branch is pushed and whose pull request could not be opened ends `pushed`, not failed,
and the next settle pass opens the pull request from what the record keeps, once. Where the code host refused, the run ends failed and
keeps the same: approving the ticket again opens the pull request without running the agent.

## Two state labels on one ticket

Each pass looks for tickets, open or closed, with two state labels and leaves the one the newest
run and the settling of its pull request say: six calls per repository, one page of ten tickets
for each pair, each pass reading the page after the last pass's and then starting again. Where that cannot be told the ticket is left as it is. `heph:ready` is never removed.

## Calling work off

Closing a ticket cancels its queued workloads, and removing `heph:ready` cancels the run still
waiting on it. A running workload is stopped by neither; `POST /api/workloads/:id/cancel` does
that. A label removed while a workload of the ticket is held is taken to be the control plane's
own removal and cancels nothing.

## Diagnosing failures

A run that fails or times out says what stopped it
([ADR 0044](../docs/adr/0044-a-failed-run-is-diagnosed-by-one-short-call-with-no-tools.md)). The
ticket shows it, the next attempt is given it with where the time went, and a cause in the system
that stops three tickets in seven days is proposed once as an unapproved ticket.
`HEPH_DIAGNOSE=off` turns it off; `HEPH_HARNESS_REPOSITORY` says where the proposal goes.

## Running it hosted

The control plane is also built as a release in a container, for Fly with Neon as the
database. On a laptop nothing changes: it is still started with `mix run --no-halt`, and every
setting below is off unless its variable is set.

### Build and run the image

The image holds the compiled release and nothing else: no settings, no keys, no credentials,
and no model key or repository code. Everything is read from environment variables when it
starts.

```
# from the repository's root: the image holds the dashboard, which is built from ../dashboard
docker build -f control-plane/Dockerfile -t hephaestium-control-plane .

# bring the database to the current schema, as the platform does before a deploy
docker run --rm -e DATABASE_URL=ecto://user:password@host/database \
  hephaestium-control-plane /app/bin/migrate

# run it, with the health listener on 8080
docker run -e DATABASE_URL=ecto://user:password@host/database -e HEPH_HEALTH_PORT=8080 \
  -p 8080:8080 hephaestium-control-plane
curl -i localhost:8080/health
```

`fly.toml` is the Fly configuration: `release_command` runs `/app/bin/migrate` on a temporary
machine made from the new image before the running machines are replaced, and a non-zero exit
stops the deploy. Deploy to one machine from the repository's root, which is the build context the image needs
(`fly deploy --config control-plane/fly.toml --ha=false`). Creating
the app, the Neon project and the secrets is done by hand once, and is not part of the image.

### Settings

`DATABASE_URL` is the database; a release will not start without it. It is not a `HEPH_` setting and is not in `deploy/settings.txt`.

The table is made from `deploy/settings.txt` by `scripts/render-settings-tables.sh --write`; change the setting there, never here. The class says where a setting is given (`secret` and `variable` by the deploy workflow, `local` on the machine, `external` by something else) and the kind how it is checked; both are explained at the top of that file.

<!-- settings:begin ; generated from deploy/settings.txt by scripts/render-settings-tables.sh, do not edit between the markers -->
| Setting | Class | Kind | Default | What it is |
| --- | --- | --- | --- | --- |
| `HEPH_API_SECRET_KEY_BASE` | secret | `secret` | none | The key sessions are signed with, at least 32 bytes |
| `HEPH_API_GITHUB_CLIENT_ID` | secret | `text` | none | The GitHub App's client id, for sign-in |
| `HEPH_API_GITHUB_CLIENT_SECRET` | secret | `secret` | none | The GitHub App's client secret, for sign-in |
| `HEPH_WEBHOOK_SECRET` | secret | `secret` | none | The webhook secret, which turns on POST /webhooks/github |
| `HEPH_APP_KEY` | secret | `secret` | none | The private key of the App the control plane acts as |
| `HEPH_REVIEW_APP_KEY` | secret | `secret` | none | The private key of the review App, which approves a pull request |
| `HEPH_API_ALLOWED_LOGINS` | variable | `text` | none | The GitHub logins that may sign in, comma-separated |
| `HEPH_REPOSITORIES` | variable | `repositories` | none | The repositories whose tickets are taken in |
| `HEPH_APP_ID` | variable | `text` | none | The id of the App the control plane acts as |
| `HEPH_REVIEW_APP_ID` | variable | `text` | none | The id of the review App |
| `HEPH_ATHENAEUM_REF` | variable | `text` | none | The Athenaeum release lenses and skills are read from |
| `HEPH_REVISIONS` | variable | `int:0-` | none | Revisions a failing pull request gets |
| `HEPH_RERUNS` | variable | `int:0-` | none | Re-runs of a cancelled check |
| `HEPH_WORKLOAD_TIMEOUT` | variable | `int:60-14400` | `3600` | Seconds a workload may run |
| `HEPH_DIAGNOSE` | variable | `flag:on/off` | `on` | off stops failed runs being diagnosed |
| `HEPH_HARNESS_REPOSITORY` | variable | `repository` | none | Where a cause that stops several tickets is proposed |
| `HEPH_REVIEWS` | variable | `repos` | none | Repositories whose pull requests are reviewed under lenses |
| `HEPH_COMPLETENESS` | variable | `repos` | none | Repositories whose merged tickets are judged complete or not |
| `HEPH_CLOSURES` | variable | `repos` | none | Repositories where a ticket is closed when its verdict is met; each must also be in HEPH_COMPLETENESS |
| `HEPH_AUTOMERGE` | variable | `repos` | none | Repositories whose approved, green pull requests are merged |
| `HEPH_OPEN_LIMIT_MULTIPLIER` | variable | `multiplier` | `1.5` | Open tickets as a multiple of the connected slots |
| `HEPH_PROVEN_SLOTS` | variable | `int:1-64` | `1` | The most slots a worker is counted at, after a passing soak |
| `HEPH_INTEGRATION` | variable | `repos` | none | Repositories whose epics are delivered on one integration branch |
| `HEPH_SUBAGENTS` | variable | `repos` | none | Repositories whose runs may start subagents |
| `HEPH_SEARCH` | variable | `repos` | none | Repositories whose runs may search the web |
| `HEPH_FETCH_DOMAINS` | variable | `hosts` | none | Hosts a run may fetch a page from, where it may search |
| `HEPH_OBSERVE` | variable | `observe` | none | Named read-only observations a run may make, as owner/name=one+two |
| `HEPH_SLO_NOTICE_REPOSITORY` | variable | `repo` | none | The one repository a burnt service-level budget is told in |
| `HEPH_SLO_OBJECTIVES` | variable | `kv` | `window_days=28,delivery=0.8,merge=0.8,merge_hours=24,waste=0.35,availability=0.99,spend_usd=10.0` | The objectives of the service levels, replacing the defaults one by one |
| `HEPH_OTEL_ENDPOINT` | variable | `url` | none | Where the spans of each run are sent, as OTLP over HTTP |
| `HEPH_SKILL_JUDGEMENT` | variable | `repos` | none | Repositories whose runs have each skill they loaded judged as followed or not |
| `HEPH_ACTION_JUDGEMENT` | variable | `repos` | none | Repositories whose runs have what they did judged, before the push, as serving the ticket or not |
| `HEPH_CALIBRATION_GATE` | variable | `repos` | none | Repositories where a judge below its threshold cannot block or approve alone |
| `HEPH_CALIBRATION_MIN_AGREEMENT` | variable | `share` | `0.8` | The share of a person's labels a judge must agree with |
| `HEPH_CALIBRATION_MIN_SAMPLE` | variable | `int:1-` | `20` | The labels a judge needs before it can be below its threshold |
| `HEPH_CALIBRATION_REPEATS` | variable | `repos` | none | Repositories whose labelled lens readings and completeness verdicts are judged again on purpose, to measure the flip rate; each repeat is a paid judgement |
| `HEPH_CALIBRATION_REPEAT_EXTRA` | variable | `int:1-5` | `1` | The most extra judgements of one input that are ever asked for |
| `HEPH_CALIBRATION_REPEAT_SUBJECTS` | variable | `int:1-50` | `5` | The most inputs asked again in one hourly run |
| `HEPH_API_PORT` | local | `int:1-65535` | none | Starts the HTTP API on this port |
| `HEPH_API_BASE_URL` | local | `url` | none | The address the API is served at, which the sign-in callback is built from |
| `HEPH_API_STATIC_DIR` | local | `path` | none | A directory holding the built dashboard, which the API serves |
| `HEPH_DASHBOARD_URL` | local | `url` | none | The dashboard's public address, which comments link to |
| `HEPH_HEALTH_PORT` | local | `int:1-65535` | none | Starts the health listener on this port |
| `HEPH_DB_SSL` | local | `flag:true` | none | true connects over TLS and verifies the server |
| `HEPH_DB_POOL_SIZE` | local | `int:1-1000` | `10` | The size of the connection pool |
| `HEPH_PG_SOCKET_DIR` | local | `path` | none | Connect through the Postgres Unix socket in this directory |
| `HEPH_LOG_LEVEL` | local | `enum:debug/info/warning/error` | `info` | The log level of a release |
| `HEPH_OBAN_NOTIFIER` | local | `enum:pg/postgres` | `postgres` | How Oban nodes are told of a job |
| `HEPH_RECURRING_JOBS` | local | `enum:on/off` | `on` | off stops the recurring jobs, so a preview's database can suspend |
| `HEPH_EXECUTOR_LINK` | local | `enum:local/workers` | `local` | workers lets executors on developers' machines run the workloads |
| `HEPH_LEASE_SECONDS` | local | `int:10-3600` | `120` | How long a claimed workload stays held after the last event or heartbeat |
| `HEPH_CLAIM_WAIT_SECONDS` | local | `int:1-55` | `25` | How long a claim waits for a workload before answering there is none |
| `HEPH_WORKSPACE_KEEP_HOURS` | local | `int:0-` | `72` | Hours a run that did not complete keeps its checkout |
| `HEPH_MIN_FREE_MB` | local | `int:0-` | `10240` | Megabytes free below which no run is started; 0 turns the check off |
| `HEPH_EXECUTOR` | local | `path` | `executor` | The executor program a local run starts |
| `HEPH_RUNS_DIR` | local | `path` | none | Where runs are kept |
| `HEPH_BIN` | local | `path` | `heph` | The heph program intake builds workloads with |
| `HEPH_GH` | local | `path` | `gh` | The gh program calls to GitHub are made with |
| `HEPH_STALLED_MINUTES` | local | `int:1-10080` | `60` | Minutes a ticket may wait with nothing happening before it is shown and told as stalled |
| `HEPH_PREPUSH_ROUNDS` | local | `int:0-` | `2` | Rounds a run reads its own change under lenses before it pushes; 0 reads nothing |
| `HEPH_COMPLETENESS_INTERVAL_HOURS` | local | `int:1-8760` | `24` | Hours between checks of merged tickets for completeness |
| `HEPH_COMPLETENESS_RECHECKS` | local | `int:0-100` | `7` | Times a ticket judged incomplete is checked again |
| `HEPH_BUILD_COMMIT` | local | `text` | none | The commit the image was built from, set by the image |
| `HEPH_BUILD_COMMIT_TIME` | local | `text` | none | When that commit was made, set by the image |
| `HEPH_MIGRATION_DATABASE_URL` | external | `url` | none | The database as the migrate command connects to it; Neon's direct connection |
| `HEPH_OBSERVATIONS_FILE` | external | `path` | none | The file on the machine that runs work which defines each observation HEPH_OBSERVE names |
| `HEPH_PROBE_URL` | external | `url` | none | The host the probe workflow asks; the production host when unset |
| `HEPH_CONTAINER` | external | `text` | none | The image a worker runs agent work in |
| `HEPH_CONTAINER_NETWORK` | external | `text` | none | The network a worker's container is given |
| `HEPH_CONTAINER_PROXY` | external | `url` | none | The proxy a worker's container reaches the network through |
| `HEPH_WORKER_TOKEN` | external | `secret` | none | The token a worker claims work with |
| `HEPH_STACK_SERVICES` | external | `text` | none | The services (docker, browser) a worker's machine provides to a repository's stack, comma-separated |
| `HEPH_SKIP_UNAVAILABLE` | external | `text` | none | Names (docker, mix, or all) a test run may skip because the machine lacks them; a test that needs one fails otherwise |
<!-- settings:end -->

What more there is to know of each setting:

- `HEPH_MIGRATION_DATABASE_URL`: The database as the migrate command connects to it, if it is not `DATABASE_URL`: Neon's direct connection, because a migration holds an advisory lock for its whole run and the pooler does not keep a session.
- `HEPH_DB_SSL`: `true` connects over TLS, verifying the server's certificate against the system's roots and its hostname. Neon requires TLS.
- `HEPH_DB_POOL_SIZE`: The size of the connection pool (10 if not set).
- `HEPH_LOG_LEVEL`: `debug`, `info`, `warning` or `error`. A release logs at `info` if not set, which leaves out every SQL query (they are logged at `debug`, with their parameters); development and tests keep their own level. Raise it to `debug` to find a fault, no rebuild.
- `HEPH_OBAN_NOTIFIER`: `pg` or `postgres` (the default); see below.
- `HEPH_HEALTH_PORT`: Starts the health listener on this port. Off if not set.
- `HEPH_REPOSITORIES`: The repositories whose tickets intake takes in, `owner/name` comma-separated. None named means every one the control plane is told of.
- `HEPH_REVIEWS`: Repositories whose pull requests are reviewed under lenses.
- `HEPH_ATHENAEUM_REF`: The Athenaeum release that lenses and skills are read from, such as `v0.17.0`.
- `HEPH_COMPLETENESS`: Repositories whose merged tickets are judged complete or not.
- `HEPH_CLOSURES`: Repositories where a ticket is closed when its verdict is met; each must also be in `HEPH_COMPLETENESS`, which the deploy script checks.
- `HEPH_COMPLETENESS_INTERVAL_HOURS`, `HEPH_COMPLETENESS_RECHECKS`: Hours between checks of merged tickets, and how many times a ticket judged incomplete is checked again. A number above zero, and a whole number of at least zero.
- `HEPH_AUTOMERGE`: Repositories whose approved, green pull requests are merged.
- `HEPH_REVISIONS`, `HEPH_RERUNS`: Revisions a failing pull request gets, and re-runs of a cancelled check. A whole number of at least zero; both off if not set.
- `HEPH_PREPUSH_ROUNDS`: Rounds a run reads its own change under lenses before it pushes (2 if not set; 0 reads nothing).
- `HEPH_WORKLOAD_TIMEOUT`: Seconds a workload may run, 60 to 14400 (3600 if not set).
- `HEPH_DIAGNOSE`: `off` stops failed runs being diagnosed.
- `HEPH_HARNESS_REPOSITORY`: The repository a cause that stops several tickets is proposed in, as `owner/name`.
- `HEPH_EXECUTOR`, `HEPH_RUNS_DIR`, `HEPH_BIN`, `HEPH_GH`: The executor program, where runs are kept, the `heph` program and the `gh` program a local run uses.
- `HEPH_WORKSPACE_KEEP_HOURS`, `HEPH_MIN_FREE_MB`: Hours a run that did not complete keeps its checkout (72), and the megabytes free below which no run is started (10240; 0 turns the check off).
- `HEPH_PG_SOCKET_DIR`: Connect through the Postgres Unix socket in this directory instead of TCP.
- `HEPH_RECURRING_JOBS`: `on` (the default) or `off`: off stops the recurring jobs, so that a preview's database can suspend.
- `HEPH_BUILD_COMMIT`, `HEPH_BUILD_COMMIT_TIME`: The commit the image was built from and when it was made, set by the image from its build arguments.
- `HEPH_SUBAGENTS`, `HEPH_SEARCH`: Repositories (comma-separated) whose runs may start subagents, and may search the web for documentation. Both are off for a repository not listed; see ADR 0047. Default: none.
- `HEPH_FETCH_DOMAINS`: Hosts a run may fetch a page from, for the repositories `HEPH_SEARCH` lists. None means no page is fetched. Default: none.
- `HEPH_SKILL_JUDGEMENT`: Repositories (comma-separated) whose runs that change code have each skill they loaded or were given judged after the run, by one short call of the runtime for each skill: followed, not followed or unknown, with a quotation of the run. Each call is a paid step of the run. Off for a repository not listed; see ADR 0056. Default: none.
- `HEPH_ACTION_JUDGEMENT`: Repositories (comma-separated) whose runs that change code have each call that could change or reach something (a command, a write, an edit, a fetch, a search, a subagent) judged after the agent has finished and before anything is pushed, by one short call of the runtime: serves, side effect or unknown, with a quotation of the call. A call judged a side effect ends the run as failed with the workspace kept and nothing pushed. The call is a paid step of the run. Off for a repository not listed; see ADR 0065. Default: none.
- `HEPH_CALIBRATION_GATE`: Repositories (comma-separated) where a model judge whose agreement with a person's labels is below its threshold cannot block or approve alone: a lens is then advisory and a person approves, and a completeness verdict does not close its ticket. Off for a repository not listed; see ADR 0056. Default: none.
- `HEPH_CALIBRATION_MIN_AGREEMENT`, `HEPH_CALIBRATION_MIN_SAMPLE`: The share of a judge's labelled sample that must agree with the person (a number above 0 and at most 1), and how many labels it needs before it can be below that. Default: 0.8 and 20.
- `HEPH_INTEGRATION`: Repositories (comma-separated) whose epics are delivered on an integration branch `epic/<number>`, with one pull request for the whole epic; see ADR 0051. An epic's label `heph:integration` or `heph:per-child` overrides it. Default: none.
- `HEPH_OBSERVE`: Named read-only observations a run may make, per repository: `owner/name=statements+logs`. The machine defines each in the file `HEPH_OBSERVATIONS_FILE` names; see ADR 0048. Default: none.
- `HEPH_SLO_NOTICE_REPOSITORY`: The one repository (`owner/name`) where a burnt service-level budget is told, as a ticket that says what to look at, once for each budget and window, and where each alert (ADR 0061) is told, once a day while it stays true. Nothing is raised unless it is set; see ADR 0053. Default: none.
- `HEPH_SLO_OBJECTIVES`: `key=value,key=value` objectives of the service levels (`GET /api/slo`, the dashboard's Health page): `window_days` (28), `delivery` (0.8), `merge` (0.8), `merge_hours` (24), `waste` (0.35), `availability` (0.99), `spend_usd` (10). Each replaces its default; an unknown key or a value out of range stops the start. Default: the defaults.
- `HEPH_OTEL_ENDPOINT`: An `http://` or `https://` address of an OTLP collector. Set, the spans of each run (the workload, its steps and its gates, with what each cost as the unit and the amount) are sent to `<address>/v1/traces` when the run's record is kept, in a process of its own, so a collector that is down loses spans and delays nothing; see ADR 0062. Default: none: nothing is made or sent.
- `HEPH_OPEN_LIMIT_MULTIPLIER`: How many tickets may be open at once, as a multiple of the connected slots (default 1.5); see ADR 0046. A number above zero.
- `HEPH_PROVEN_SLOTS`: The most slots a worker is counted at, once a soak (`GET /api/soak?hours=24&slots=N`) has passed at that many with no collision, loss or intervention; see `docs/isolation.md`. With none set a worker is counted at one slot until a soak has passed at more.
- `HEPH_APP_ID`, `HEPH_APP_KEY`: The App the control plane acts as on GitHub, with its private key held in the variable itself (`HEPH_APP_KEY_FILE`, a path, is what a laptop uses; the variable wins if both are set). With these, each call about a repository is made with a short-lived token of the App's installation on it and a repository the App is not installed on is refused; without them `gh` acts with the credential it holds.
- `HEPH_REVIEW_APP_ID`, `HEPH_REVIEW_APP_KEY`: The review App, with its private key held in the variable itself, for a platform whose secrets are variables. `HEPH_REVIEW_APP_KEY_FILE` (a path) still works and is what the laptop uses; if both are set the variable is used.
- `HEPH_API_PORT`: Starts the HTTP API (the login and the read-only endpoints) on this port. Off if not set. When it is set the next four are needed, and the control plane does not start without them.
- `HEPH_API_SECRET_KEY_BASE`: The key sessions are signed with, at least 32 bytes (`openssl rand -base64 48`). `HEPH_API_SECRET_KEY_BASE_FILE` names a file that holds it. Changing it signs everyone out.
- `HEPH_API_GITHUB_CLIENT_ID`, `HEPH_API_GITHUB_CLIENT_SECRET`: The GitHub App's client id and a client secret, for its user authorization. `HEPH_API_GITHUB_CLIENT_SECRET_FILE` (and `_ID_FILE`) name files that hold them.
- `HEPH_API_ALLOWED_LOGINS`: The GitHub logins that may sign in, comma-separated, compared without regard to case. Empty lets no one in.
- `HEPH_EXECUTOR_LINK`: `workers` lets executors on developers' machines run the workloads over the API (see below); `local` or unset keeps the control plane starting an executor itself. `workers` needs `HEPH_API_PORT`.
- `HEPH_LEASE_SECONDS`: With the link on: how long a claimed workload stays held after the last event or heartbeat (120).
- `HEPH_CLAIM_WAIT_SECONDS`: With the link on: how long a claim waits for a workload before answering that there is none (25; keep it under the idle time of any proxy in front).
- `HEPH_API_STATIC_DIR`: A directory holding the built dashboard (`index.html` and its assets), which the API then serves on its own listener. The image sets it. Off if not set: the API then answers exactly as it did without it. The control plane does not start if it is set to a directory with no `index.html`.
- `HEPH_WEBHOOK_SECRET`: The webhook secret itself, for a platform that keeps secrets as variables (Fly). Turns on `POST /webhooks/github` as the file variable does, is read for each delivery, and is refused together with `HEPH_WEBHOOK_SECRET_FILE`.
- `HEPH_WEBHOOK_SECRET_FILE`: The path of a file holding the webhook secret, which turns on `POST /webhooks/github` (see below). Off if not set; it needs `HEPH_API_PORT`, and the control plane does not start if the file is empty or cannot be read. The file is read again for each delivery, so the secret can be rotated without a restart.
- `HEPH_DASHBOARD_URL`: The dashboard's public address, such as `https://heph.example`. Set, the comments on a ticket and a pull request carry the outcome, the spend and a link to the run, and not what the agent wrote (its account, its question, the diagnosis of a failed run, what a revision says of each finding, a run's reason, and a review's findings and notes), which is read on the run's page behind the login. A run's reason becomes one of a few fixed phrases (a gate failed, the push was refused, the run timed out); a review's comment says how many findings there are, and where to read them. Not set, those comments carry the agent's words as they always did. Separate from `HEPH_API_BASE_URL` on purpose: a laptop sets that for the login and has no public address to point to.
- `HEPH_API_BASE_URL`: The address the API is served at, such as `https://heph.example`. The callback is `<base>/auth/callback`. Cookies are marked secure unless this is `http://`.

The settings that name repositories (`HEPH_REVIEWS`, `HEPH_COMPLETENESS`, `HEPH_CLOSURES`, `HEPH_AUTOMERGE`, `HEPH_INTEGRATION`, `HEPH_SUBAGENTS`, `HEPH_SEARCH`, `HEPH_SKILL_JUDGEMENT`, `HEPH_ACTION_JUDGEMENT`, `HEPH_CALIBRATION_GATE`, `HEPH_SLO_NOTICE_REPOSITORY`, and the repository before the `=` of `HEPH_OBSERVE`) may name only repositories in `HEPH_REPOSITORIES`. The deploy script checks that, and the kind and range of each setting, before it changes anything; the control plane does not check membership at start. Every setting is listed once, with its kind and default, in `deploy/settings.txt`, and `scripts/check-settings.sh` fails when this table, the runbook, `config/runtime.exs` or the deploy workflow disagrees with it.

`GET /health` answers `200` with `{"status":"ok"}` when the database answers a query, and `503`
with the reason when it does not or does not answer within two seconds. Nothing else is served.
The Claude and GitHub tokens are used only by the executor, which does not run in the container,
so the container is given neither.

### The API and the login

With `HEPH_API_PORT` set, a listener of its own serves a login and the endpoints below. Everything
except the three login routes and `GET /api/health` is behind a session, and any other request is
`401`, a path that does not exist included. A route answers only the method it is listed with:
every other method is `405`. What writes is a person's own writes, each with a session and a CSRF
token (cancel, move, reply, answer what a pull request was handed over for (the same route as a
reply, which the body tells apart), mark a finding, label a judge's call, make or revoke a device token),
the `POST` routes of the executor link below, which exist only while the link is on, and the
webhook route, which exists only while webhooks are on.

| Route | What it gives |
| --- | --- |
| `GET /auth/login`, `/auth/callback`, `/auth/logout` | The login (GitHub App user authorization), and ending the session. Logout is a `GET`, so it can be sent cross-site; all it can do is sign the person out. |
| `GET /api/session` | The login of the session. |
| `GET /api/tickets` | The tickets with workloads: title, how many workloads, the latest and its state (`limit`, `offset`). |
| `GET /api/tickets/:owner/:name/:number` | A ticket's workloads and what it spent. |
| `GET /api/workloads/:id`, `/events`, `/steps` | A workload; a page of its events (`after`, `limit`); the steps its record lists. The workload, its events and a ticket's page (`GET /api/tickets/:owner/:name/:number`) also answer a device token as a bearer token, for a login still on the allowlist, with what the same login's session reads: `heph watch` reads them so. Every other read ignores a bearer token. |
| `GET /api/workloads/:id/events/stream` | The events after `after` (or `Last-Event-ID`), then each one as it is kept, as server-sent events, until the event that finishes the workload. |
| `GET /api/spend/tickets/...`, `/epics/...`, `/branch`, `/days` | The spend roll-ups, with spend by model that answered (`by_model`) and by runtime (`by_runtime`); `unknown` is what a record did not say. |
| `GET /api/questions` | Workloads that ended blocked with a question, for tickets with no later workload. |

With `HEPH_API_STATIC_DIR` set, any `GET` or `HEAD` outside `/api`, `/auth` and `/worker` is answered
with the file it names, or with `index.html` when it names none and has no file extension (so a reload
of a page of the dashboard works), or `404` when it has an extension and no file. These files need no
session; they hold no data. A path that could leave the directory is `404`.

A person signs in with GitHub, and the login must be on `HEPH_API_ALLOWED_LOGINS`; the allowlist
decides who may open the API and gives no authority over a repository. The session is a signed
cookie (secure, http-only, same-site `Lax`, eight hours) holding the login and nothing else, and is
checked against the allowlist on every request. A login state is good for one callback and ten
minutes.

Wiring the GitHub App for the first time (the live flow has not been exercised against github.com):
set the App's callback URL to exactly `<HEPH_API_BASE_URL>/auth/callback`; the flow asks for no
OAuth scopes. The user token the login is given is kept, sealed with a key made from
`HEPH_API_SECRET_KEY_BASE`, in a cookie of its own that lives as long as the session, because the
dashboard's reply to an agent's question is made with it, as the person; nothing else reads it and
signing out drops it. The App therefore needs Issues write for that reply (a user token can do no
more than the App and the person may). The token is not refreshed: with "Expire user authorization
tokens" on, a reply made after it has lapsed is a `401` that asks the person to sign in again. The
full list of the App's settings is in [the runbook](../docs/runbook-hosted-control-plane.md). Check
that a login that is on the list reaches `GET /api/session` and one that is not gets `403`.

### The executor link

With `HEPH_EXECUTOR_LINK=workers` the control plane no longer starts an executor: a workload is
left `queued` until the executor of the person who approved its ticket asks for it. Off, none of
these routes exists and the API is as it was. The executor opens every connection (a long poll
and plain `POST`s, so nothing listens on the developer's machine and any proxy carries it). It
holds a device token and nothing else.
The executor's side is `heph worker --control-plane URL` (see the repository README), which takes the
token from `HEPH_WORKER_TOKEN`, `HEPH_WORKER_TOKEN_FILE` or `~/.config/hephaestium/worker-token`.

| Route | Who | What it does |
| --- | --- | --- |
| `GET /api/csrf` | session | The CSRF token the two writes below need. |
| `POST /api/workloads/:id/cancel` | session + CSRF | Cancels a workload. A queued one with no lease ends `cancelled` at once (`200`), keeping the reason "cancelled by <login>", and is never claimed afterwards; one an executor holds is asked to stop through its lease (`202`) and ends `cancelled` when the executor says so; one that has ended is `409` and unchanged; none is `404`. Present with the executor link on or off. |
| `GET /api/schedule` | session | `open`, `limit`, `in_flight`, `needs_you`: the tickets counted against the limit on open ones. |
| `GET /api/slo?days=N` | session | The service levels over the last `N` days (1 to 90; the window of `HEPH_SLO_OBJECTIVES` if not given): five indicators, each with its objective, value, budget, sample and what to look at, or `unknown` and why; see ADR 0053. |
| `GET /api/tickets/:o/:n/trace` | session | The ticket's whole life as one tree of spans built from what is stored (the approval, each run with its steps and gates, pushes, the pull request as last seen, what was announced on it), each run hung from what caused it and saying what started it; with a diagnosis by rule (a category and the spans it cites) and a list of what the control plane keeps no record of. Works with no exporter set; see ADR 0063. |
| `GET /api/tickets/:o/:n/attempts/diff?a=&b=` | session | What two runs of the ticket recorded differently (what each was given and what came of it), and what they recorded the same; 400 without both ids, 404 if either is not a run of the ticket. |
| `GET /api/alerts` | session | The alerts true now (workers absent, database over its quota, disk without room, runs failing past their objective), each with its name, what was seen and the path of its runbook in `docs/runbooks/`; see ADR 0061. |
| `GET /api/health` | none | `{"status":"ok"}` while the database answers, otherwise 503 and the reason, for a probe from outside the platform (`scripts/check-control-plane.sh`); it tells nothing else. |
| `GET /api/fleet?slots=N` | session | What `N` slots (1 to 64; the connected ones if not given) would do, predicted from the last 14 days of records: runs and tickets a day, cost, wait for a slot, the constraint that binds, and the back-test that sets earlier predictions beside what happened. Predicts nothing, and says how few, with fewer than 20 runs; see ADR 0054. |
| `GET /api/queue` | session | `waiting`: the runs not yet given, in the order they would be, each with its ticket, kind, age, due time, whether it is pinned and what it waits for. |
| `GET /api/tickets/:owner/:name/:number/findings` | session | Every finding the lenses made on the ticket, those read before a push and those of the reviews: lens, round, text, whether it was fixed or raised again as far as the next reading says, and whether a person marked it wrong. |
| `POST /api/findings/mark` | session and CSRF token | `{"workload", "key", "wrong"}`: a person's word that a finding was wrong, or taking it back. Kept with their login. |
| `GET /api/lenses/precision?repository=` | session | For each lens, the findings raised, fixed, raised again and marked wrong, and the share not wrong. |
| `POST /api/workloads/:id/move` | session + CSRF | `{"to": "top"|"bottom"}`, `{"up": n}`, `{"down": n}`, `{"before": id}` or `{"after": id}`. Pins what it takes to give that order. `200`; `400` for a body that is not a move; `404` for no workload; `409` for one not waiting. |
| `GET /api/outcomes?group=&days=&change_size=&ticket_size=` | session | Delivery, review rounds, rework, cost, time and the post-merge verdict grouped by skill, lens, release or model, with each measure's sample size and unknowns (ADR 0052). |
| `GET /api/export?table=&format=&days=&limit=&include=` | session | One table of runs, skills, findings, verdicts or spend as CSV or JSON, joinable by workload id and ticket key; agent text only with `include=agent_text`. |
| `GET /api/refusals?days=N` | session | How many actions the executor itself refused, per day (ADR 0059). |
| `GET /api/calibration` | session | Per judge and lens: sample, agreement, false pass and false fail, flip rate, and whether it is below its threshold (ADR 0056). |
| `GET /api/labels/queue` | session | The next unlabelled judgement a person is asked to label. |
| `POST /api/labels` | session + CSRF | `{"id", "call"}`: a person's call on a judgement offered by the queue. |
| `GET /api/tickets/:o/:n/review-effort` | session | The review rounds a ticket needed and each lens's findings, resolved or still there. |
| `GET /api/workloads/:id/account`, `/gates` | session | What the agent said, cleaned; the gates a run ran with their last lines. |
| `POST /api/tickets/:o/:n/reply` | session + CSRF | A person's reply to a question the agent asked, sent to the ticket. |
| `GET /api/device-tokens` | session | The person's own tokens: name, when made, last seen, revoked. |
| `POST /api/device-tokens` | session + CSRF | `{"name": "laptop"}`: makes a token. It is in the answer once and is kept only as a hash. |
| `POST /api/device-tokens/:id/revoke` | session + CSRF | Revokes one of the person's tokens; what it held lapses at once. |
| `POST /worker/claim` | bearer token | Waits for a workload the token's login approved. `200` with `workload`, `lease.seconds` and `nextSequence`, or `204`. |
| `POST /worker/workloads/:id/events` | bearer token | `{"events": [...]}`, kept in order by the stream's rules; each moves the lease on. A rule broken is `422` and the workload is failed. A batch sent again is accepted without being kept twice. |
| `POST /worker/workloads/:id/heartbeat` | bearer token | Moves the lease on. The answer, like the events', says `cancel: true` once a person has cancelled the workload: the executor stops what it runs and sends how it ended (cancelled) and its record. |
| `POST /worker/workloads/:id/record` | bearer token | The run record, at the end. Kept as the local runner keeps it, and the lease is let go. |

The two kinds of write never stand in for each other: a worker route ignores a session cookie
and a browser route ignores a bearer token. A request about a workload the token does not hold
(it lapsed, was let go, or is another person's) is `409`.

A claim is a lease that ends `HEPH_LEASE_SECONDS` after the last event or heartbeat, checked by
the clock on every request. A workload whose lease lapses is put back on the queue only if the
stream has no `deliveryBegan` event (nothing could have been pushed) and it has been put back
fewer than twice; otherwise it is failed, as a lost run is locally. The events the lost run said
stay kept (events are append-only) and the next claim says where the numbering goes on
(`nextSequence`). A workload whose approver's executor is not connected waits, for as long as it
takes.

### Webhooks

With `HEPH_WEBHOOK_SECRET_FILE` set, the API also serves `POST /webhooks/github`, and the control
plane learns what happened from GitHub's deliveries instead of asking every minute. Off, the route
does not exist and the control plane polls as before.

A delivery is accepted only if `X-Hub-Signature-256` is the HMAC-SHA256 of the exact body under the
secret (compared in constant time); anything else is `401` before the body is read, stored or
enqueued. A good one is answered `202` after one transaction that keeps its `X-GitHub-Delivery` id
and one job; a delivery id seen before is `200` and nothing more, and ids are forgotten after a
week. The job holds only the control plane's own event (kind, repository, number, actor, time,
delivery id) and never GitHub's payload. A delivery for a repository not in `HEPH_REPOSITORIES`, or
of a kind not subscribed to, is acknowledged and dropped.

Subscribe the App to `issues`, `issue_comment`, `pull_request`, `pull_request_review`,
`check_run`, `check_suite`, `status` and `push`. The last three checks events and the pull request
events also keep the record of each pull request (its state and the state of its checks) that the
board and the ticket page read, which the hourly poll repairs. A delivery is a hint to look: the handler reads the current state through
the tracker and the code host and calls what the poll calls, so a late or repeated delivery does
nothing and a forged approval is no approval.

With webhooks on, the six jobs that read the code host (intake, settling, keeping pull requests
current, judging merges, rolling up epics, answering replies) run once an hour, each at its own
minute, and once when the control plane starts, as the backstop for a delivery that was dropped.
A pass that finds work a delivery should have woken logs `missed delivery of <kind>`. A workload
that ends settles its pull request at once, because no webhook says that it ended.

### Oban's notifier and Neon's pooler

Neon's pooled connection is pgbouncer in transaction mode: a server connection is lent for one
transaction and then taken back, so a session never keeps a `LISTEN`. Oban's default notifier
is `LISTEN`/`NOTIFY`, so through the pooler it would connect, appear to work and never be told
anything.

The hosted configuration sets `HEPH_OBAN_NOTIFIER=pg`, which is `Oban.Notifiers.PG`: the
notifier uses Erlang's process groups and sends nothing through the database. It was chosen over
a direct connection for the notifier because Oban's Postgres notifier listens on the connection
settings of the Repo, so a second, direct URL for it alone is not possible without every query
also using the direct connection, which gives up the pooler (Neon's direct connections are
limited in number, and the pooler is what lets a small compute serve many clients). Anything the
notifier carries is a hint that makes Oban act sooner; without it queues still poll, so a lost
notification costs latency, not a job.

The reason it is correct here and the condition on it: `pg` only reaches the nodes of one Erlang
cluster. The control plane runs as one machine, where that is every node. A second machine that
is not clustered would not be told what the first did, and would only poll. If the control plane
ever runs on more than one machine, either cluster them or use `HEPH_OBAN_NOTIFIER=postgres`
with `DATABASE_URL` set to the direct connection.

Not shown: this has not been run against a pooled Neon connection, because none was available.
What is shown is that the setting selects the notifier (`hosted_config_test.exs`).
