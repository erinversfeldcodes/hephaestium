# 0088. The worker image holds the load helper alone, under the name `heph`, and a check that it holds what the skills name

## Status

Accepted

## Context

Athenaeum's `verify-and-followup` skill tells a run to show a test under CPU load with `heph load -- <command>`, the helper that [the isolation table](../isolation.md) names as how load is bounded. The published worker image (`heph-worker-gazebolang:0.132.0`) holds `claude`, `gh`, `heph-hook`, `just`, `node`, `npm` and `npx` in `/usr/local/bin` and no `heph`. A contained run that follows the skill got "command not found", and nothing could have said so beforehand: the skill was released and measured on the host.

The `heph` command is the whole of the control: `heph worker`, `heph run`, `heph attach` and the rest start workers, run tickets and talk to the control plane and the code host. A contained run must not gain any of it.

## Decision

- **The image gets the load helper and nothing else of `heph`.** A second binary, `heph-load`, is built from the same crate (`crates/heph/src/bin/heph-load.rs`), and the same `load` module is its whole program. It is in the release's tarball beside `heph`, `executor` and `heph-hook`, and the image installs it, root-owned and read-only, as `/usr/local/bin/heph`.
- **The name is `heph`, so the skill's text stays true.** The skill says `heph load -- <command>`; it is Athenaeum's and already released and pinned by repositories. A different name would need a new Athenaeum release and a second text for the host, where `heph load` is the command. Under the name `heph` the same words are true on the host and in the container, and no Athenaeum change is needed.
- **The helper refuses everything but `load`.** It takes `load -- COMMAND [ARGUMENT...]`, the helper's own `load --burn SECONDS` that its burners are started with, and `--version` (`-V`), which the release's version check needs and which prints `heph-load X.Y.Z`. Every other command, every other flag and every other shape of these is refused with status 2 before anything is started. It is not the `heph` command with parts disabled: the other commands are not linked into the binary, so there is nothing to enable. Tests: `crates/heph/tests/load_front.rs`.
- **The limits are the helper's and are shown on both programs.** The 120 second cap, the 5 minutes in a run, at most half the cores at the lowest priority, none started on a loaded machine, and the end of the load with its command are tested in `crates/heph/tests/load.rs` against `heph` and against `heph-load`. The code was not rewritten: `heph load` on the host is the same function.
- **A shipped helper cannot be told the machine is idle.** `HEPH_LOADAVG` is read only in a build with the `test-hooks` feature, which the Dockerfile and the release do not turn on.
- **A check names what the skills name.** `worker-image/skill-commands.txt` lists each command the skills of the pinned Athenaeum release name in backticks as something to run, with the skill that names it, and how the list was made. `scripts/check-skill-commands.sh` fails when a listed command is not installed by the image's Dockerfiles (read as text, in the final stage of each: a `COPY` into a bin directory, an `ln -s`, an `apt-get install`, the Rust image's cargo directory, the npm package for `claude`), and, with `--pinned`, when the pinned release names a command the list lacks or the list names one the release no longer does. CI runs it, and `scripts/test-check-skill-commands.sh` shows it refusing a planted missing command, an image with no `heph`, a use or a comment taken for an install, a command installed only in a builder stage, and a skill that names a command the list lacks. `scripts/test-worker-image.sh` runs each listed command in the built image.

## What the agent could do with the binary it is given

- Run any command under `heph load --`. It could already run that command itself, through its own shell and the command check that judges it; the helper adds no authority over what runs, only load beside it.
- Start up to half the machine's cores of busy loops at the lowest priority, for at most 120 seconds, and 5 minutes in all by the helper's own count. It cannot reach the network, a token, the control plane or the code host with it; it reads and writes no repository state.
- Get around its own bounds, if it tries. The count of the 5 minutes is a ledger file in the run's directory (`HEPH_LOAD_LEDGER`, default `.heph-load.jsonl`), which the run owns; the helper's burner, `load --burn SECONDS`, can be started directly, one at a time, for at most 130 seconds each; and `HEPH_LOAD_CORES` can only lower what the helper uses. The bound is therefore for an honest run, as it is on the host, and it is a bound on what a run does by following the skill. What holds against a run that does not is the container's own: the user with no capabilities, `no-new-privileges`, the limited network, the executor's timeout on the run, and the command check's refusal of the commands that make load otherwise ([ADR 0070](0070-each-shell-command-is-judged-by-parsing-it-in-a-hook-and-a-command-it-cannot-judge-is-refused.md)).

## Not decided here

- Whether a repository's own image (the managed repository's image, which the control plane will own) holds the helper: this ADR is the two images this repository builds. Any image that is meant to run a run following the skills needs the same, and the check is how to know.
- Whether the burners should refuse to start outside the helper that started them. That would make the bound hold against a run that wants to escape it; it is a change to `load`, and none is made here.

## Consequences

- A release's tarball holds a fourth binary, and the base image installs it. A release before this one has no `heph-load`: `--hook-from release` fails for it, saying so, as it does for a release before the command check.
- A new skill release that names a command in backticks fails the check until the list says so and the image holds the command. The check reads the Dockerfiles and does not build an image; the image's own test does.
- `heph --version` in the image prints `heph-load X.Y.Z`. A run that reads it will not mistake the helper for the whole command.
