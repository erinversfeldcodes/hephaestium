# What parallel and unattended runs share, and what keeps them apart

Runs that go at once share one machine, one control plane and one code host, and each of the
things below has caused an outage when it was shared without a bound. Each is named with how it
is isolated or bounded now, and where that is shown. What a day of running shows of all of it is
`GET /api/soak` (see the end).

| Shared | Isolated or bounded by | Shown by |
| --- | --- | --- |
| **Processes** | Layer 3 of [the guardrails](guardrails.md#3-filesystem-and-processes) states how each command's processes are bounded and stopped, and what it does not stop. | the guardrails document |
| **CPU load**: a test shown under load | `heph load` bounds it (in a worker image `heph` is the load helper alone and refuses every other command, so the skill's text is true there and nothing else of `heph` is: [the worker image](worker-image.md#what-a-skills-commands-need)): 120 seconds each and 5 minutes in a run, at most half the cores at the lowest priority, none on a machine already loaded, and it ends with the command that asked for it. Once a run has had its 5 minutes the helper refuses further load: the command still runs, without load, and the refusal is in the record and the pull request. The commands that make load otherwise (`yes`, `stress`, endless loops) are refused to the agent by its runtime's deny list and by the hook that reads each command as a shell would ([ADR 0070](adr/0070-each-shell-command-is-judged-by-parsing-it-in-a-hook-and-a-command-it-cannot-judge-is-refused.md)), so a wrapper or a path does not get past them; what a script or a `make` recipe runs is not read, so the bound that holds is the helper's own. | `crates/heph/tests/load.rs` (on `heph` and on the helper alone), `crates/heph/tests/load_front.rs`, `crates/executor/tests/load_run.rs` |
| **The database a test needs** | A run is given a database of its own on a server that holds nothing else, made and dropped with the run, and a role that can drop nothing it did not make. A run that only reads is given none. The cluster's lock is waited for within a bound, and every command on it has one. A contained run is not given that one, which is on the host and unreachable from a container: it is given a PostgreSQL started for it, from its repository's own image, in a container of its own under the run's limits (its user, no capabilities, no new privileges, the capped `/tmp` the data lives in), on a Docker network that is internal and shared only by that run's containers, with a password of its own; it is checked from the run's network before the address is given, and where the image has none or the repository needs none the variable is absent and the agent is told. It is removed with the run, by the worker when the executor was killed, and by the worker's sweep at start. | ADR 0043 and [ADR 0091](adr/0091-a-contained-run-is-given-a-postgresql-started-for-it-in-a-container-of-its-own-on-a-network-only-its-containers-share.md); `crates/heph/tests/run_database.rs`, `crates/heph/tests/worker.rs`, `crates/heph/tests/container_database.rs`, `crates/executor/tests/container_database.rs` |
| **The disk** | A workspace is the run's own directory and is removed when the run completes, and kept for an hour otherwise; the machine's free space is looked at before a claim, and a worker below its minimum takes none; the shared tool caches are filled from and published back within a size limit. | `crates/heph/tests/worker.rs`, `crates/heph/tests/caches.rs` |
| **Branches** | A ticket has one implementation or revision queued or running at a time, and a newer request replaces the queued one; its branch is its own (`heph/<ticket>-…`, and `-restart-<n>` when it is started again), pushed plain, never forced, so a branch that has moved is refused and merged in. | `control-plane/test/control_plane/scheduling_test.exs`, `resume_test.exs`; `crates/executor/tests/deliver*.rs` |
| **The files of a repository** | A ticket may name the paths it may change, and a run's push is refused when it touches a file outside them ([ADR 0071](adr/0071-a-ticket-may-name-the-paths-it-may-change-and-a-push-outside-them-is-refused.md); layer 6 of [the guardrails](guardrails.md#6-output)). Two tickets of one repository whose lists could share a file are not run at once: the second waits in the queue and the board says which ticket holds the path. A ticket with no list is neither limited nor held, so two such tickets that change the same files still run at once and meet at the merge. | `crates/executor/tests/change_paths.rs`, `control-plane/test/control_plane/path_holding_test.exs`, `path_overlap_test.exs` |
| **What is open**: how many tickets are in hand | New tickets start only within a limit on open ones (a multiple of the connected slots, `HEPH_OPEN_LIMIT_MULTIPLIER`), nothing starves, and a person's move is respected. | ADR 0046; `scheduling_test.exs` |
| **The network** | Layer 4 of [the guardrails](guardrails.md#4-network) states the internal network and its proxy. | the guardrails document; `scripts/container-network.sh` |
| **Where an agent runs** | An unattended worker runs agents only in a container unless it was started `--uncontained` ([ADR 0064](adr/0064-an-unattended-worker-runs-agents-only-in-a-container-unless-told-otherwise.md)); it starts the executor with `--require-container`, which fails a workload before its agent starts when no image is set. `heph run` runs wherever it is run and says that the agent has no boundary when no container is set. Layers 3 and 4 of [the guardrails](guardrails.md) say what a container holds. | ADR 0064; `crates/heph/tests/worker.rs`, `crates/heph/tests/run.rs`, `crates/executor/tests/container.rs` |
| **Credentials** | Layer 5 of [the guardrails](guardrails.md#5-secrets) states what an agent can learn of the credentials that exist. | the guardrails document |
| **A repository's stack**: a service a journey is driven through | Stack commands run on the host, in the run's workspace, as the worker's account, and **not in the container** the agent and the gates run in: the container has no way to start a service beside itself. What bounds them is the manifest's own timeouts and what is left of the run's time, the variables the stack names and no others, and a stop that always runs. A command's processes are stopped when it ends, so a service that has to outlive `start` is handed to something that is not its process group (a container daemon, `setsid`). A machine says which services it can provide with `HEPH_STACK_SERVICES` (see below); a stack that needs one it does not provide is skipped, with the reason. Two runs on one machine share its ports and its daemon. | `crates/executor/tests/stack.rs`, `stack_run.rs` |
| **The control plane's database** | When it struggles, nothing new is taken on and the wait grows only once for each wait that ends; how long each outage lasted is logged. | `control-plane/test/control_plane/backpressure_test.exs` |
| **The code host** | The control plane acts as an App with a token of its installation on each repository, short-lived and renewed, rather than as a person. | `control_app_test.exs`, `github_acts_as_app_test.exs` |
| **A worker's slots** | The control plane counts a worker's slots at no more than a soak has shown safe (`HEPH_PROVEN_SLOTS`), and at one until that is set. | `control-plane/test/control_plane/soak_test.exs` |

## What a machine says it can provide to a stack

A manifest's `[stack]` names the services it needs (`services = ["docker", "browser"]`) and the
variables it needs (`requires`). A worker's machine says which services it provides with
`HEPH_STACK_SERVICES`, a comma-separated list of the same names, set in the environment of the
worker, which starts the executor with its own environment less its tokens and the run database's
variable. It is unset on a machine
that provides none, and then every stack that names a service is skipped, with the services the
machine provides said in the reason, and never started halfway. The names are the repository's
and the machine's to agree on; nothing checks that a name is true, so a machine lists only what it
has. A stack with no `services` runs wherever the other gates pass.

## Raising the parallelism

Slots are raised only after a soak passes. A soak is a stretch of unattended running, a day at
least, of the number of slots to be raised to. `GET /api/soak?hours=24&slots=N` (behind the
login) reads what the control plane kept over the last hours and says:

- how many runs there were and the most that were under way at once;
- each **collision**: a run that failed over something it shares (a branch that moved, a database
  or a workspace that already existed, a full disk, a lock or an address in use);
- each **loss**: a run lost because its executor or the control plane stopped, or put back on the
  queue;
- each **intervention**: a run a person cancelled, a ticket started again, a move in the queue.

The rule for passing, and that `HEPH_PROVEN_SLOTS` is set to N only then, is
[ADR 0068](adr/0068-a-soak-raises-the-slot-cap-by-a-written-rule-and-a-release-is-gated-on-the-red-team-run.md); a worker is counted at one slot until it is set.

Before a day is run at N slots, the simulation is run with N workers and its audit must hold:
[simulation](simulation.md) says what it claims and what it does not show. It does not replace the
day: it runs invented workers against a stand-in code host, and finds what no real day would find
soon, such as two runs of one ticket at once, a lease held past its end, a delivery made twice
or spend counted twice. The measured runs so far are
[12 workers](../control-plane/sim/reports/full-seed1-w12.txt) and
[8 workers](../control-plane/sim/reports/full-seed1-w8.txt) (three seeds each, in the same
directory, as are 2 and 4): every hypothesis held, over 196 workloads and 82 leases ended by the
clock at 12 workers, and 133 and 60 at 8. It found one defect, which is fixed and
described on that page.

What a soak has not yet shown is not shown here: no day has been run. The report and the cap are
built and tested against made-up days, and no day of real runs has passed.

## The worker image

A built image, with the toolchain of gazebolang, and how to build and test it, is [the worker image](worker-image.md); this section is what any image must hold.

A run in a container (`--container IMAGE`, or `HEPH_CONTAINER` for a worker) runs the agent's
command check from the image, because the container holds only the run's work directory and cannot
reach the executor on the host. The image must hold the check at one fixed path:

```
/usr/local/bin/heph-hook
```

It is `heph-hook`, a binary of the same release as the executor, in the release's tarball
(`heph-vX.Y.Z-linux-arm64.tar.gz` or `heph-vX.Y.Z-linux-x86_64.tar.gz`: take the one for the
**image's** architecture, which is the architecture of the machine's Docker daemon, not of the
machine that built the executor). The Linux builds are static (musl), so they run in any Linux
image. A minimal image, with the release for its architecture copied in, root-owned and read-only:

```dockerfile
# TARGETARCH is arm64 or amd64; the tarball names are linux-arm64 and linux-x86_64.
FROM alpine:3.22 AS hook
ARG VERSION
ARG TARGETARCH
RUN case "$TARGETARCH" in arm64) p=linux-arm64;; amd64) p=linux-x86_64;; esac \
 && wget -qO- "https://github.com/erinversfeldcodes/hephaestium/releases/download/v${VERSION}/heph-v${VERSION}-${p}.tar.gz" \
  | tar -xz -C /tmp \
 && install -m 0555 -o root -g root "/tmp/heph-v${VERSION}-${p}/heph-hook" /heph-hook

FROM your-agent-image
COPY --from=hook --chmod=0555 --chown=root:root /heph-hook /usr/local/bin/heph-hook
```

The agent runs as the host's user, with no capabilities and `no-new-privileges`, so it cannot
change a root-owned file in the image. `VERSION` is the version of the executor the worker runs
(`executor --version`).

Before the agent starts, the executor runs `/usr/local/bin/heph-hook --version` once in the image
with the same limits and network the run's commands have and nothing mounted, and does not start
the run when:

| What is wrong | What the workload fails with |
| --- | --- |
| There is no file at the path | `the worker image IMAGE cannot run its command check at /usr/local/bin/heph-hook: there is no such file` |
| It is not executable by the run's user | `... it is not executable by the run's user` |
| It is built for another CPU architecture | `... it is built for another CPU architecture: the image is amd64 and this executor runs on arm64` |
| It is another release | `the command check in the worker image IMAGE at /usr/local/bin/heph-hook is version A, and this executor is version B; they must be the same release` |

Each message ends with what to build the image with. A run is never started with a check that
would refuse every command.

What the check enforces is on its own command line (`--deny` and `--fetch-domain`), taken from
the same list as the settings, and not read from the settings file, which is in the one directory
the agent can write. The runtime reads the settings file for the hook's command, and whether it
reads it again after it starts is not known (`docs/guardrails.md`): an agent that rewrote the
file and a runtime that re-read it would loosen the check. The directory that holds it cannot be
made read-only, because the runtime writes its own state there.

### A repository's image

A repository may name its own worker image in its manifest (`[worker] image`), built `FROM` the base
worker image ([how and why](worker-image.md#a-repositorys-own-image)). The base holds the `heph`
hook, `gh`, Node, Claude Code and the load helper; the repository's layer holds its toolchain.
What the image is does not change what a run may do:

- **Same limits, whatever the image.** The `docker run` line is built from the run's own settings.
  The image is one word of it. A repository's image gets the same user, `--cap-drop ALL`,
  `no-new-privileges`, executable `/tmp` capped at 1 GiB, limited network and proxy, single mount
  and command check as the base (`crates/executor/tests/repository_image.rs`).
- **A manifest cannot widen them.** The only key it has is the image reference, which the schema
  refuses if it holds whitespace, so no flag rides in it, and nothing it says reaches a limit.
- **The image must be built on this release's base.** The executor reads the base label
  `dev.hephaestium.worker-base` and refuses, before the first command and with the run blocked, an
  image that lacks it or carries another major or minor version. Then the command check's version
  must be exactly this release's, as for every image.

## Dropping into a run that is not live

`heph attach RUN` (the run's workload id or its directory), on the machine that holds the run,
starts a container of the run's own image and resumes the agent's session in it, with a terminal
([ADR 0080](adr/0080-a-person-drops-into-a-run-that-is-not-live-in-a-container-with-the-runs-own-limits-and-no-token-that-pushes.md)).
It opens no port.

- **The same limits.** The container's flags are those of the run's commands, built by the same
  function with `--tty` added: the run's user, `--cap-drop ALL`, `no-new-privileges`, the
  executable `/tmp` capped at 1 GiB, the limited network and its proxy. The run's work directory is
  mounted at the same path and nothing else. The command is `claude --resume <session id>` with the
  settings file the agent was started with and `--setting-sources user`, so the command check and
  the deny list are the agent's. The container is named `heph-attach-<run id>-<pid>` and removed
  when the person leaves (`--rm`).
- **No credential the agent did not have.** The session is given the agent's credential for the
  model, by name, and never the token that pushes, so a push the person asks for is made by the
  runtime's own commands under the same check, with nothing to push with. The person's own
  environment does not reach the container.
- **Refusals.** A live run (its lock is held, or a process works under it), a run with no record, a
  record that names no session, a runtime other than Claude Code (Cortex Code is not supported
  yet), a workspace that was removed, a session store that is missing, settings with no command
  check, a run whose container was not recorded (`container.json`, written by the executor) and one
  whose network was not limited and not said to be open. Each says which.
- **What is recorded.** `interactive-sessions.jsonl` in the run's directory gets a `started` and an
  `ended` line: the operating system's user, the GitHub login where `--github-login` is given, the
  times, the seconds, the exit, the process, and `turnsBy: person`. With `--control-plane` (and the
  device token the worker uses) `heph attach` reports it when the person leaves, and a worker on the
  machine reports what was not reported, so a control plane that was down is caught up
  ([ADR 0081](adr/0081-a-sitting-in-a-run-after-it-ended-is-reported-on-its-own-route-and-kept-once-by-when-it-started-and-its-process.md)).
  The control plane keeps each sitting once, shows it on the run's page (who, when, how long, turns
  by a person, and no words), and counts the run as one intervention in the soak.
- **What it does not stop.** The session's transcript is the runtime's own, in the run's session
  store on the worker, and holds what the agent saw, secrets included, and now what the person
  said. It is kept and removed with the workspace. A person in the session can do what the agent
  could: read the workspace and reach what the proxy allows. The settings file is read, not
  regenerated; an agent that rewrote it is met only by the check that it still names the image's
  command check.

## Open: an observation from inside a container

A design question, not a decision. It is written down because ADR 0048 said that an observation
whose identity is dangerous if read is for a machine that runs work in a container, with the helper
outside it, and
[ADR 0067](adr/0067-an-observation-runs-where-the-agent-runs-and-a-subagents-spend-is-the-runtimes-to-report.md)
found that nothing makes that true: the helper is a script written beside the workspace that runs
the executor binary by its path on the host, and a container mounts only the work directory. In a
container the helper has nothing to run, so today an observation is for a run that is not
contained, and there the agent's account can read the file that holds the credential.

The question is how an agent in a container can ask for an observation, which runs on the host
with the observation's own identity, without the container being given more than the workspace.

| Option | How it works | What it would let an agent do |
| --- | --- | --- |
| Mount the executor binary and the observations file | The container sees the host's executor and the file that names each observation and its credentials, and the helper runs in the container. | Everything an uncontained run can: read every credential in the file, including those of observations the repository was not given, and make the calls itself. This undoes the reason for the container and is refused. |
| A socket in the work directory, served by the host | The executor on the host listens on a Unix socket made inside the workspace; the helper in the container writes an observation's name and arguments to it, and the host runs it with the identity and returns the output, with secret values taken out. | Name any observation the repository was given, with arguments, as often as it likes, and read the output. It cannot read a credential or name an observation it was not given, but a socket in the workspace is as reachable as the workspace is: anything that can write the work directory can use it, and the arguments are the agent's input to a host process, so the host must treat them as untrusted. |
| A request file the host answers | The helper writes a request to a folder in the workspace and waits; the executor, on the host, reads each request, runs it as above and writes the answer beside it. | The same as the socket, but through files and so slower, with nothing listening that a stray process could connect to. The host reads only a fixed shape, and a request that is not in it is dropped. |
| A network service on the container's internal network | The host's observation service sits on the internal network of [the guardrails](guardrails.md#4-network), behind the proxy, which permits that one address. | The same calls again, and it widens the network rule: the proxy must now allow an address that is not the outside's, and anything else on the network can reach it. The most to build and the most to hold. |
| No observation from a container | Observation stays for uncontained runs, as ADR 0067 says. | Nothing is widened. A run that needs an observation is run uncontained, with its identity made harmless if read, and the guardrails say so. |

**A recommendation**: keep the last as the rule until a use needs the second or third, and then
build the request file, not the socket. Both give an agent the same reach (the named observations of
its repository, never a credential), and the file has no listener to attack, takes only a fixed
shape, and can be limited by the number of requests a run may make and recorded in the run's
record. Neither should be built without three things first: a test that an agent in a container
cannot read the observations file or name an observation its repository was not given, a limit on
requests for each run, and an output that is data to read and never an instruction. The mount of the
executor binary and the network service are not recommended: the first gives up what a container is
for, and the second spends the network rule for no more than a file would give.
