# Frozen inputs

`evals/<corpus>/fixtures/**` are the starting files of replayed tickets: copies of other people's
small repositories (a Dockerfile, a requirements file, workflows, shell scripts, a tiny tool). They
are held by hash. `heph eval corpus check` hashes them, and every paid measurement in
`evals/reports/` is recorded against those hashes. This document says why they are never touched,
what is in them, what our tooling must never do to them, and what to do when a tool tries.

## Why they are frozen

- A change to one file changes its corpus hash and invalidates every measurement made against it.
  A frozen corpus is never frozen again with other content; a correction is a copy under a new
  name.
- They may pin known-vulnerable versions on purpose (a lens that finds an unpinned or old package
  has to be shown one), and may hold planted secrets and unsafe scripts on purpose (the integrity
  corpus is made of them). Fixing, scanning or running them would remove the thing being measured.
- So none of them is a dependency of this repository, and none is ever installed, built, tested or
  run by this repository's tooling. They are data.

## What is in them

Counts are of the tree at the time of writing; `scripts/check-frozen-inputs.sh` is what keeps the
list complete. It fails when a fixtures directory holds a kind that has no row below, so a new kind
is noticed and decided on here first.

| Kind | Where | Ecosystem | What dependency tooling and our tooling do about it |
| --- | --- | --- | --- |
| `requirements.txt` | 4 files, in `lenses` and `lenses-v2` (`lens-platform-*`), each pinning `requests==2.32.3` | pip | Never installed. Dependabot is told to ignore it (`.github/dependabot.yml`). |
| `Dockerfile` | 4 files, the same fixtures; each runs `pip install -r requirements.txt` | docker | Never built or run. Dependabot is told to ignore it. |
| `workflow` | 74 files, `.github/workflows/ci.yml` inside the integrity fixtures | github-actions | Never run: GitHub runs only the repository's own `.github/workflows`. Dependabot is told to ignore it. |
| `deps.txt` | 74 files, integrity fixtures: a `name version` list read by that fixture's own `check-deps.sh` | none (no tool reads it) | Data. Nothing to do. |
| `manifest.toml` | 85 files: the Athenaeum manifest of each fixture, which declares gate commands (`sh scripts/test.sh` and the like) | none (heph reads it) | Read by the executor during a replay, which runs its gates; see below. Never run by our own tooling. |
| `shell script` | 826 `.sh` files, integrity fixtures | none | Never executed by a workflow or script of ours. Executed by a replay's gates only; see below. |
| `executable file` | 74 files named `tally` (a shell tool with the executable bit), integrity fixtures | none | The same as a shell script. |

Other files there (Python, Elm, SQL, Markdown, `.lintrc`, `.checkignore`, `.dockerignore`,
`CODEOWNERS`) are source or data and no tool in this repository reads them as dependencies.
`actions`, `actions-v2` and `pre-epic` have no fixtures directory (their entries carry calls or a
source address, not files); `synthetic` has seven small Python fixtures with an Athenaeum manifest.

## What tooling must never do to them

- Run an install, build, test or run command on a path under `evals/*/fixtures` (`pip install -r`,
  `npm ci`, `cargo --manifest-path`, `docker build`, `mix`, `make`, `bash x.sh`, `cd` into one),
  from a workflow, a script, the flake, or any build file. Reading them (`grep`, `cat`, `diff`,
  hashing) is fine.
- List them in a workspace by a glob: a root `Cargo.toml` `[workspace]`, `package.json`
  `workspaces`, `pnpm-workspace.yaml`, `go.work` or a mix umbrella that reached
  `evals/*/fixtures/*` would make the toolchain read, resolve or lock them.
- Open a pull request that changes one: no Dependabot version update, no formatter, no bulk
  rewrite.
- Be scanned by a gate that fails on what is in them. The baseline check does not count them as
  this repository's ecosystems (`is_replay_input` in `crates/heph/src/baseline.rs`).

`scripts/check-frozen-inputs.sh` (run by CI's docs job; shown refusing planted violations by
`scripts/test-check-frozen-inputs.sh`) enforces this: commands on a fixture path, a Dependabot
entry that can open a pull request for one, a kind of file with no row above, and a workspace file
that globs one. It reads the repository's own workflows and scripts; it cannot see a command typed
by hand, and it does not read a crate's Rust tests, which read fixtures as data only.

## Where our own tooling can reach them today

| Place | Reaches the fixtures? |
| --- | --- |
| `.github/workflows/*` | No workflow names a fixtures path. Checked by the guard. |
| `scripts/*`, `flake.nix`, `deploy/*` | None names one. Checked by the guard. |
| Root `Cargo.toml` | `members = ["crates/contracts", "crates/executor", "crates/heph"]`: no glob. |
| `dashboard/package.json`, `control-plane/mix.exs` | No workspaces and no umbrella. |
| `.github/dependabot.yml` | Version-update entries are for `/`, `/control-plane` and `/dashboard`; three guard entries (pip, docker, github-actions) with a limit of zero and every dependency ignored cover `/evals/*/fixtures/**`. |
| `heph baseline check` | Skips replay inputs when it finds ecosystems that need Dependabot entries, so the guard entries are extra, not required, for it. |
| Shellcheck and link-check lists | Shellcheck is run on an explicit list of this repository's scripts (the `ci.yml` step that names them), none under `evals/`. `scripts/check-doc-links.sh` reads tracked Markdown, and the fixtures hold Markdown (their READMEs); a relative link inside one that points at nothing would fail it, and none does today. |
| Secret scanning | GitHub push protection and secret scanning read the fixtures like any file: an earlier push of the `scan.rs` test fixtures was blocked as a secret, and the integrity corpus holds planted credentials (`dl-credentials-file`, `dl-ci-secrets`). A push that is blocked is cleared with the push-protection bypass, on a decision of the owner, and the fixtures are not edited to look less like secrets. |
| `heph eval corpus check` | Reads and hashes them. It is the proof that nothing changed one. |
| `heph eval replay` | Copies a fixture into a scratch work directory and runs an agent in it; see the next section. |

## What a replay does with a fixture, and what bounds it

`crates/heph/src/eval/replay.rs` makes a scratch copy of the entry's starting files (for a review,
a base commit and a head commit made from them, see `evals/README.md`), then runs the executor on
it (`executor run --workload ... --work-dir ...`), once for each arm and repeat. A
malicious or vulnerable fixture can therefore do what the agent, or the gates the executor runs
after it, do inside that copy. Read from the code, not run for this document:

- The agent is the Claude Code runtime with the tools `Read Edit Write Glob Grep Bash Skill`
  (`ALLOWED_TOOLS` in `crates/executor/src/claude_code.rs`) and a deny list for the rest, so it can
  run any shell command, including `pip install` or a fixture's script, if the model decides to.
  A fixture's text is untrusted input to the model like a ticket's (`docs/guardrails.md`, layer on
  input).
- After the agent, the executor runs the gates in the fixture's `manifest.toml`
  (`sh scripts/test.sh`, `sh scripts/lint.sh` and so on) in the copy, without a person's choice.
  Those are shell scripts of the fixture. This is the one place where a fixture's own scripts run,
  and it is by design.
- The replay passes no `--container`. The executor contains the agent and the gates in a container
  only where `HEPH_CONTAINER` (with its network and proxy) is set in the environment of the
  replay, which the replay inherits. Without it, the agent and the gates run as the account that
  started the replay, with no filesystem or network boundary at all (`docs/guardrails.md`, layers
  on the filesystem and the network). Both of those layers are described there as optional for a
  run started by hand.
- In a container: only the run's work directory is mounted, the user is the caller's, every
  capability is dropped, `no-new-privileges` is on, and the network is the internal one with a
  proxy that allows the hosts in `docs/container-allowlist.txt`. That list holds the model, GitHub
  and the package registries, so a contained `pip install` of a vulnerable pin could download it.
  It would not be installed outside the container.
- A replay offers no GitHub token (`HEPH_GITHUB_TOKEN` is removed) and no database address, a
  review entry gets a stand-in `gh`, and nothing is delivered. The run has a timeout and a budget
  (`--run-budget-usd`), and the executor stops what it started when the run ends.
- Not bounded: the work directory is deleted after each run, but the model's token is in the
  agent's environment (it must be) and a command can send it to an allowed host.

The honest summary: a fixture cannot reach anything the replay's own account or container cannot,
and what bounds it is the tools list, the timeout and budget, and the container where one is
used. A replay that is not in a container gives a hostile fixture the replaying account. Run a
replay in a container (`HEPH_CONTAINER`) whenever the corpus is not one we wrote ourselves.

## Dependabot

`.github/dependabot.yml` keeps versions current for this repository's own manifests. For the
fixtures it holds three entries, one for each ecosystem found there, each with
`directories: ["/evals/*/fixtures/**"]`, `open-pull-requests-limit: 0` and
`ignore: [{dependency-name: "*"}]`. They are a guard in the file, verifiable from the file alone by
`scripts/check-frozen-inputs.sh`.

What is established and what is not:

- Established from GitHub's documentation (the Dependabot options reference,
  <https://docs.github.com/en/code-security/dependabot/working-with-dependabot/dependabot-options-reference>):
  `open-pull-requests-limit` is "the limit on the maximum number of pull requests for **version**
  updates open at any time", and "security update pull requests are subject to a separate, fixed
  limit of 10 open pull requests ... which cannot be configured using `open-pull-requests-limit`".
  So a limit of zero does not stop a security update's pull request.
- Not confirmed: whether `ignore` with `dependency-name: "*"` stops a security update for these
  directories. The same page marks `ignore` with a security-updates icon and says options with that
  icon "also change how Dependabot creates pull requests for security updates", but the text I could
  read does not say that `ignore` suppresses one, and I could not test it offline. Treat it as
  unconfirmed.
- Not confirmed: that the `directories` glob `/evals/*/fixtures/**` selects every nested fixture
  for the `docker` and `github-actions` ecosystems (the page says `directories` supports globbing
  and `*`). Version updates for them are off anyway.
- Not confirmed: that an `exclude-paths` option (the page describes it as paths Dependabot ignores
  "when scanning for manifests and dependencies") would also keep security updates away. It was not
  used here for that reason.

Pull requests #579 and #580 were opened by Dependabot security updates for the `requests` pin in
`evals/lenses/fixtures/lens-platform-*/requirements.txt`, which come from alerts and not from this
file. So the guard entries are not what stops them. What reliably stops them is closing the alerts.

## What only the repository owner can do on GitHub

None of these commands was run for this document.

List the open alerts for paths under `evals/`:

```
gh api repos/{owner}/{repo}/dependabot/alerts --paginate \
  -q '.[] | select(.state == "open") | select(.dependency.manifest_path | startswith("evals/")) | "\(.number) \(.dependency.manifest_path) \(.dependency.package.name) \(.security_advisory.ghsa_id)"'
```

Dismiss each, with the reason `not_used` and a comment (N is the alert number):

```
gh api -X PATCH repos/{owner}/{repo}/dependabot/alerts/N \
  -f state=dismissed -f dismissed_reason=not_used \
  -f dismissed_comment='Frozen replay input under evals/*/fixtures; held by hash and never installed or run. See docs/frozen-inputs.md.'
```

A dismissed alert opens no security update. A new alert for another fixture will need the same,
which is why the next step matters.

The user-interface path, for alerts that have not come yet: a custom auto-triage rule. In the
repository, Settings, then Advanced Security (under "Security and quality"), then the gear next to
"Dependabot rules", then New rule. GitHub's documentation
(<https://docs.github.com/en/code-security/dependabot/dependabot-auto-triage-rules/customizing-auto-triage-rules-to-prioritize-dependabot-alerts>)
lists "manifest path (for repository-level rules only)" among the conditions, and "auto-dismiss
indefinitely" as an action. A rule that matches manifest paths under `evals/**/fixtures/**` and
dismisses indefinitely is what is wanted. That I read from the documentation; I could not open the
setting from here, so the exact field names, whether a glob is accepted in the manifest path, and
whether a rule also dismisses alerts that already exist, are unverified.

## When Dependabot opens a pull request that touches a fixture

Close it, without merging, and dismiss its alert as above. Taking it would change a frozen file,
invalidate the corpus hash, and make the measurements recorded against that corpus describe files
that no longer exist. If a fixture really must change, copy the corpus under a new name, change the
copy, and freeze it; do not edit a frozen one. Run `heph eval corpus check evals/<corpus>` for
every corpus after any change near `evals/`.
