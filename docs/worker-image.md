# The worker image

A worker started with `--container IMAGE` runs the agent, the repository's setup and its gates in
a container of that image, which holds the run's work directory and nothing else of the machine.
This page is the image: what is in it, how it is built, how a worker uses it, and what a contained
gate needs from the network. The contract the image must meet (the command check at a fixed path,
of the executor's own release, for the image's architecture) is
[The worker image](isolation.md#the-worker-image); this is how to meet it.

There are two images here, built one on the other (a repository may add a third of its own, built
`FROM` the first: [A repository's own image](#a-repositorys-own-image)):

| Image | Built from | Holds |
| --- | --- | --- |
| `heph-worker:<version>` | `worker-image/Dockerfile` | Debian 13 slim, git, procps, the GitHub CLI (`gh`, one pinned release), Node 24 (from the official image), the Claude Code CLI at one pinned version, `heph-hook` at `/usr/local/bin/heph-hook` and the load helper at `/usr/local/bin/heph` (both root-owned, mode 0555) |
| `heph-worker-gazebolang:<version>` | `worker-image/gazebolang.Dockerfile`, `FROM` the one above | the toolchain that `erinversfeldcodes/gazebolang`'s gates need: Rust 1.99.1 with rustfmt, clippy and `wasm32-unknown-unknown`, `just`, `cargo-nextest`, `cargo-deny`, `cargo-audit`, a C and C++ toolchain (gcc, g++, make, cmake, mold, pkg-config, clang, libclang) |

`<version>` is the version of the executor that will run them. The executor asks the image's
`heph-hook --version` before each run and refuses the run when it is another version, so the
version is not a default anywhere: `scripts/build-worker-image.sh` reads it from the executor
(`executor --version` prints `executor X.Y.Z`) and gives it to the build as `HEPHAESTIUM_VERSION`
and to Docker as the tag.

## A repository's own image

The base image (`heph-worker`) holds what every run needs and nothing of a product: Debian 13
slim, git, procps, `gh`, Node 24, Claude Code, `heph-hook` and the load helper. A repository's
toolchain is that repository's fact, so the repository builds and publishes its own image
`FROM ghcr.io/erinversfeldcodes/heph-worker:<version>`, adds what its gates need, and names it in
its manifest:

```toml
[worker]
image = "ghcr.io/acme/app-worker:0.4.0"
```

The reference is registry-qualified and has a tag or an `@sha256:` digest; `heph manifest check`
refuses a bare name, an untagged reference and any other key.

- **A run uses the image its repository's manifest names**, read after the checkout and before
  anything runs in a container. It wins over the worker's `--container` image. Where the manifest
  names none, the worker's `--container` image is used. The run's log and its record
  (`worker_image`: the image, `manifest` or `worker`, why, and the base version) say which.
- **The image must carry the base label.** The base sets `dev.hephaestium.worker-base` to the
  release it was built from, and an image built `FROM` it inherits the label. The executor reads
  the label of a manifest's image (`docker image inspect`, after pulling it if it is not there)
  before the first command, and accepts the image when the label's major and minor version equal
  this release's (`0.140.x` accepts `0.140.0` to `0.140.9`). An image with no label, one of
  another line, or one that cannot be read ends the run **blocked**, with a message that names the
  image, the label it carried and the version line required, and nothing runs in it. The hook in
  the image must still be this release's exactly (below). Rebuild the repository's image `FROM`
  the new base when a release moves the line.
- **The worker's own image is only warned about.** A `--container` image without the label is
  used, and the log says it carries none.
- **The limits are the run's, not the image's.** A repository's image runs under the same flags as
  the base: the run's user, no capabilities, no new privileges, the executable `/tmp` capped at
  1 GiB, the limited network and its proxy, one mount, the command check. Nothing a repository
  adds to its image, and nothing its manifest says, widens them
  ([isolation](isolation.md#a-repositorys-image)). The decision is
  [ADR 0090](adr/0090-a-repository-names-its-worker-image-in-its-manifest-and-the-image-must-carry-the-base-label-of-this-release-line.md).

Until a repository publishes its own image, a worker started with `--container` of the
gazebolang image below runs it for any repository whose manifest names none. That image is built
here for now; it moves to gazebolang and is removed from this repository once gazebolang
publishes its own.

## What a skill's commands need

The skills a run follows name commands to run: `heph load -- <command>` to show a test under load,
`git diff`, and whatever a later release names. A contained run that follows a skill must find each
in its image.

- **`heph` is the load helper and nothing else of `heph`.** `/usr/local/bin/heph` is the release's
  `heph-load`, installed under that name so that the skill's text is true in a container as on a
  host. It runs `heph load -- COMMAND` and prints `heph --version` as `heph-load X.Y.Z`; every
  other command and flag (`worker`, `run`, `attach`, a flag it does not know) is refused with
  status 2, and the other commands are not in the binary. A contained run gains nothing that
  reaches the control plane or the code host. The limits are the ones in
  [the isolation table](isolation.md): 120 seconds each, 5 minutes in a run, at most half the cores
  at the lowest priority, none on a loaded machine. Why, and what a run could do with it, is
  [ADR 0088](adr/0088-the-worker-image-holds-the-load-helper-alone-under-the-name-heph-and-a-check-that-it-holds-what-the-skills-name.md).
- **A check names what the skills name.** [`worker-image/skill-commands.txt`](../worker-image/skill-commands.txt)
  lists each command the skills of the pinned Athenaeum release name in backticks as something to
  run, the skill that names it, and how the list was made.
  `scripts/check-skill-commands.sh --pinned` fails when a listed command is not installed by the
  Dockerfiles, or when the pinned release names a command the list lacks. It reads the Dockerfiles
  and builds nothing, so it shows what they say and not what a built image holds;
  `scripts/test-worker-image.sh` runs each listed command in the built image. CI runs the check,
  and `scripts/test-check-skill-commands.sh` shows it refusing planted faults. When the pin is
  raised and a skill names a new command, the check fails until the list and the image have it.

## Get it: a release publishes it

A release publishes both images, so a worker starts from a published image and **nothing is built
locally**. The workflow `worker-images` (`.github/workflows/worker-images.yml`) runs when the
release workflow finishes. For the release's version it builds each image on a linux/amd64 and a
linux/arm64 runner with `--hook-from release` (so the hook is the release's own and its version
equals the executor's), runs `scripts/test-worker-image.sh` against each image, and only when every
check passed pushes `ghcr.io/erinversfeldcodes/heph-worker:<version>` and
`ghcr.io/erinversfeldcodes/heph-worker-gazebolang:<version>`, each a manifest of both
architectures, and writes each digest into the release notes. There is no `latest` tag. (Each
architecture's image is also pushed as `<version>-amd64` and `<version>-arm64`, which the manifest
is made from; start a worker from `<version>`.) The images hold no credential and no configuration.
It is a workflow of its own, so a failed image build never affects the release: the release stays
published, the run fails, and a person runs it again (Actions, worker-images, Run workflow, `version`).

```sh
heph worker --control-plane https://<host> --container ghcr.io/erinversfeldcodes/heph-worker-gazebolang:<version> --workloads 3
```

A package on the registry is private when it is first created. After the first publication a
person makes each of the two packages public once: on GitHub open the repository owner's
Packages, open `heph-worker`, Package settings, Danger Zone, Change visibility, Public, and confirm
by typing the package name; then the same for `heph-worker-gazebolang`. Until then a worker must
`docker login ghcr.io` with a token that can read packages. Later versions keep the visibility.

## Build a candidate

`scripts/build-worker-image.sh` stays for building a candidate: an image of a version no release
holds yet, or a change to a Dockerfile before it is released. It is not how a worker gets its image.

```sh
# from this repository's root, with the executor the worker will run
scripts/build-worker-image.sh --executor "$HEPH_EXECUTOR"
# or, for a version by name
scripts/build-worker-image.sh --version 0.99.1 --hook-from release
```

How the version and the source of `heph-hook` are chosen:

- The version is `--version`, else what `--executor PATH` (or `HEPH_EXECUTOR`, or `executor` on
  `PATH`) prints for `--version`. With none of them the script stops and says so; it never guesses.
- `--hook-from source` (the default) compiles `heph-hook` from this checkout in `rust:alpine`
  (musl, so a static binary) with `HEPHAESTIUM_VERSION` set, so it works before a release holds the
  version. Use it with an executor built from the same checkout: a hook of the same version and
  other code would be accepted by the version check and still differ.
- `--hook-from release` downloads `heph-v<version>-linux-arm64` or `-linux-x86_64` (the image's
  architecture, which is the Docker daemon's) from the release, and checks it against the release's
  `SHA256SUMS` before it unpacks it. Use it with an executor from `scripts/install-release.sh`.
  It fails when the release does not hold `heph-hook` or `heph-load` for that architecture.
- Both end with `heph-hook --version` printed by the built binary and compared with the version;
  `build-worker-image.sh` compares it once more in the finished base image before it builds the
  second.

Every base image and tool is pinned (images by digest; `just`, `cargo-nextest`, `cargo-deny` and
`cargo-audit` by version and by sha256, for arm64 and amd64), so the same source builds the same
image. They are raised by hand, and the release builds them: see "Get it".

## Use it

```sh
heph worker --control-plane https://<host> --container ghcr.io/erinversfeldcodes/heph-worker-gazebolang:<version> --workloads 3
```

The same as `HEPH_CONTAINER=ghcr.io/erinversfeldcodes/heph-worker-gazebolang:<version>`; for a
candidate built here, the name is `heph-worker-gazebolang:<version>` without the registry. The executor runs each command as
`docker run` with `--user HOSTUID:HOSTGID --cap-drop ALL --security-opt no-new-privileges --tmpfs
/tmp:exec,size=1g`, one read-write bind mount of the run's directory at the same path, `TMPDIR=/tmp`,
a `HOME`, and the network below (`crates/heph/src/container.rs`). The image is written for exactly
that:

- **No user, no home.** The run's user has no entry in the image. Every command, a gate that
  declares no variable included, is given `HOME=<run directory>/.tool-home`, which is inside the
  mount and never the host's, so cargo's registry cache (`CARGO_HOME` defaults to `$HOME/.cargo`)
  and Claude Code's state are the run's own and are removed with it. Nothing is written to the
  image.
- **`TMPDIR` is `/tmp`.** Whatever the host's `TMPDIR` is (on macOS a path under `/var/folders`,
  which the container does not have and the run's user could not make), a contained command gets
  `TMPDIR=/tmp`.
- **`/tmp` is executable, and capped at 1 GiB.** Docker mounts a `--tmpfs` `noexec` by default,
  and build scripts, compiler probes and `cmake` test programs run from `TMPDIR`, so they failed
  with Permission denied. The cap is a ceiling on memory the container can use for it, not a
  reservation: far above what a build script or a probe writes, and low enough that three runs at
  once cannot take a small Docker VM's memory. Why this is safe is in
  [Guardrails, section 3](guardrails.md#3-filesystem-and-processes).
- **`gh` is in the image**, at one pinned release checked against a pinned sha256 for arm64 and
  amd64 (`GH_VERSION` and `GH_SHA256_*` in `worker-image/Dockerfile`), root-owned. The image holds
  no token and no `gh` configuration: a step that is meant to read GitHub is given the read-only
  `GH_TOKEN` by the executor, by name.
- **Tools are root-owned.** `heph-hook`, Claude Code, the Rust toolchain (`/usr/local/rustup`) and
  the cargo tools are not writable by the run's user. `/tmp` is a tmpfs.
- **No credential in the image.** No token, no git configuration, no credential helper, no login.
  What a run needs is passed by name by the executor.
- **No self-update.** `DISABLE_AUTOUPDATER=1`: the pinned version is the version.
- `PATH` is the image's; the executor does not pass the host's.

Claude Code is pinned to `2.1.339` (what `claude --version` printed for the runs this was written
from). Raise `CLAUDE_CODE_VERSION` in `worker-image/Dockerfile` on purpose, and look at a run before
trusting the new one.

## What the gazebolang image holds, and leaves out

Read from gazebolang's `.athenaeum/manifest.toml`, `justfile`, `rust-toolchain.toml`,
`.cargo/config.toml` and `.github/workflows`. The gates are `format` (`just fmt-check`), `lint`
(`just lint`: clippy twice, native and wasm32), `test` (`just test`: `cargo nextest run`) and `e2e`
(`npm --prefix e2e test`: Playwright).

Held: what those four and the audit workflow run. `.cargo/config.toml` links with
`-fuse-ld=mold` on Linux, so `mold` and a C compiler are needed to build anything.

Left out, because no gate or test of the manifest runs it:

| Left out | Why | When to add it |
| --- | --- | --- |
| Playwright browsers | only `e2e` uses them. `e2e` needs the app running against a database, which a contained run is now given ([below](#the-database-a-contained-run-is-given)), and a bucket (`BASE_URL`), which it is not | when `e2e` is run in a container: `npx playwright install --with-deps chromium` in the repository's image, which also needs the Playwright CDN (below) |
| `sqlx-cli` | only `just db-migrate`, which a run does with the `web` binary or by hand; a run now has a database to apply migrations to | when a gate runs `just db-migrate` |
| `cargo-leptos` | only `just dev` and `just build-release`; the gates do not build the site | when a gate builds the site |
| `docker`, `psql` | the stack's services come from the runtime, not from inside a run | never, in the image |

## The database a contained run is given

The host's run database is an address on the host's loopback, which from inside a container is
the container's own. So a contained run is not given that one. Where the repository's manifest
declares `DATABASE_URL` in the `requires` of a gate or of its stack, the run does not only read,
and the repository's image holds PostgreSQL (`postgres`, `initdb` and `psql` under
`/usr/lib/postgresql/*/bin`, and `libnss-wrapper`, which the run's user, with no passwd entry,
needs for `initdb`), the run is given one of its own:

- a container of the repository's image, started once for the run, makes a cluster in its own
  capped `/tmp`, a role `run` (not a superuser, may make databases) and a database `app`, and
  serves them on a Docker network of the run's own that is `--internal`, so it has no route out;
- the run's commands are on that network as well as on the limited one, so `DATABASE_URL`
  (`postgres://run:<password>@heph-db-<run>:5432/app`) connects from inside their containers, and
  a container of another run, which is not on it, cannot reach it;
- the run's gates that declare `DATABASE_URL` are given the same address, and the host's is never
  passed to a contained run;
- the container and the network are removed when the run ends, and by the worker when the run's
  executor was killed and at the worker's start; the data was in memory and goes with them.

Where the image holds no PostgreSQL, the manifest declares no `DATABASE_URL` or the database could
not be reached from the run's network (it is checked with `select 1` from a container of the run
before the address is given), `DATABASE_URL` is absent and the agent's prompt says that no database
was given and why. The agent is told to use the one it has and start none of its own. The decision
is [ADR 0091](adr/0091-a-contained-run-is-given-a-postgresql-started-for-it-in-a-container-of-its-own-on-a-network-only-its-containers-share.md).

## What a contained gate needs from the network

The toolchain is in the image, so a gate needs the network only to fetch dependencies:

| Gate or step | Reaches | On the allowlist (`docs/container-allowlist.txt`) |
| --- | --- | --- |
| `lint`, `test`: cargo | `index.crates.io` (sparse index) and `static.crates.io` (crate files), over https | yes, by `.crates.io`; gazebolang's `Cargo.lock` has registry crates only and no git dependency |
| `npm ci` in `editor/` or `e2e/` | `registry.npmjs.org` | yes |
| Playwright browser install | the Playwright download host (`cdn.playwright.dev`) | no, and not in the image; adding the host widens the network, so do it only when `e2e` runs in a container |
| `format` | nothing | |
| the agent itself | `api.anthropic.com` | yes, by `.anthropic.com` |

A worker passes the network to the container in one of two ways, and a worker with neither is
refused (`contain` in `run.rs`):

- **The limited network, which is the one to use**: `scripts/container-network.sh up` makes an
  internal Docker network and a proxy that allows only the hosts on the allowlist. Then
  `HEPH_CONTAINER_NETWORK=heph-run HEPH_CONTAINER_PROXY=http://heph-proxy:3128` (or
  `--container-network heph-run --container-proxy http://heph-proxy:3128`). The container reaches
  the proxy and nothing else; cargo and npm use it through `HTTPS_PROXY`, which the executor sets.
  This is the whole of what is needed for `format`, `lint` and `test` of gazebolang, and nothing on
  this page asks for more. Checked on this image: `cargo fetch --locked` of gazebolang's 490
  crates through the proxy succeeds (73 seconds), a request to `index.crates.io` through it
  returns 200, a request to `example.com` through it is refused, and a request with no proxy
  cannot resolve any name. See [the guardrails](guardrails.md#4-network).
- **`--container-open-network`**: the container is on Docker's default network and reaches any
  host. It says that the network is not limited and widens what an agent can reach to everything;
  use it only on a machine where that has been decided (a soak on a machine with nothing else on
  it). `scripts/test-worker-image.sh` uses it because the test has no agent in it.

The image's checks need no network: the executor's probe runs `heph-hook --version` with nothing
mounted.

## Test it

```sh
scripts/test-worker-image.sh --executor "$HEPH_EXECUTOR"
```

No model call, and no credential: the clone of gazebolang is made on the host (`gh repo clone`, or
`--gazebolang DIR` for one you made) and copied into the run directory; nothing of the host's home
or tokens is passed in. It builds both images (`--skip-build` to reuse them), then, in a container
started with the executor's own flags (`--user`, `--cap-drop ALL`, `no-new-privileges`, the tmpfs
as `container.rs` states it, `TMPDIR=/tmp` and the one mount, with `HOME` inside it), checks:

- `heph-hook --version` equals the executor's version, the file is `root:root 555`, and the run's
  user cannot write it;
- `heph` is the load helper (`heph --version` is `heph-load` and the executor's version), `heph
  worker`, `heph run`, `heph attach` and `heph sync` are refused, `heph load -- COMMAND` runs and
  gives the command's answer, and every command in `worker-image/skill-commands.txt` is on `PATH`
  in both images;
- `claude --version` is the pinned version, and git and node run;
- the run's user can write its `HOME`, `/tmp` and the run directory; `HOME` is not `/`, `TMPDIR` is
  `/tmp`, and a program written to `TMPDIR` runs;
- `gh --version` is the pinned release;
- `cargo build` of a small project whose build script writes a program to `TMPDIR` and runs it
  works as the user with no passwd entry;
- the container's environment holds no credential-like variable, and the image has no git
  configuration;
- in the gazebolang image `just`, `cargo nextest`, `cargo deny`, `cargo audit`, clippy and rustfmt
  run, and `rustc` is the version in the repository's `rust-toolchain.toml`;
- the manifest's gates named by `--gates` (default `format,lint`) run as the manifest says. A gate
  whose `requires` names a variable the test does not have (`test` needs `DATABASE_URL` and
  `PIXABAY_API_KEY`; `e2e` needs `BASE_URL` and `DATABASE_URL`) is printed as `skip` with the
  reason, and is never run without it.

It prints each gate's time, and ends with the list of gates that ran. It exits non-zero on the
first sign of trouble in any check, with the command and what it printed.

Where Docker runs in a VM (Colima, Docker Desktop) the bind mount must be a directory the VM can
see: the test makes its run directory under `~/.cache/heph-worker-image` (or `HEPH_TEST_SCRATCH`)
and says so when the daemon cannot mount it.

## Sizes and times

Measured on an Apple-silicon Mac with a Colima Docker VM of 2 CPUs and 2 GB, arm64 images, a slow
download link (about 0.7 MB/s), at executor version `0.0.0-dev`:

| | On disk (`docker image ls`) | Compressed |
| --- | --- | --- |
| `heph-worker:<version>` | 971 MB | 276 MB |
| `heph-worker-gazebolang:<version>` | 3.2 GB | 800 MB |

The Rust toolchain with the wasm32 target and clippy is about 650 MB of the second image; the C and
C++ build tools and clang about 1 GB more.

| Step | Time |
| --- | --- |
| Both images, cold (every base image pulled, `heph-hook` compiled from source) | 25 minutes, most of it the pulls |
| The second image again after a change to its apt layer | under 4 minutes |
| Both images, nothing changed | 10 seconds |
| `format` gate in the container (`just fmt-check`) | 1 second |
| `lint` gate in the container (`just lint`, both clippy passes, cold dependencies) | 956 seconds with `CARGO_BUILD_JOBS=1` and `CMAKE_BUILD_PARALLEL_LEVEL=1`; with the VM's default parallelism it was killed for memory in llama.cpp's C++ at about 5 minutes |

The `lint` time includes compiling the whole dependency tree (the registry cache is the run's own,
so a second `lint` in the same run directory is much faster). Gazebolang's `lint` is therefore not
quick on a small VM: give the Docker VM 6 GB or more before a soak with three workloads, and then
the default parallelism is usable. `just test` was not run; see below.

## The workflow's checks

The images are built and tested by the release's own workflow, so a change to a Dockerfile is found
at the next release (a failed `worker-images` run, with nothing pushed), as well as by
`scripts/test-worker-image.sh` run by hand before. The workflow's shape (it tests before it pushes,
only its push job writes, every action is pinned, no `latest`) is read from the file by
`scripts/check-worker-images-workflow.sh`, which CI runs.

## What this does not settle

- **Cargo's cache is the run's.** `HOME` is the run directory's `.tool-home`, so the gates of one
  run share cargo's downloads and build output, and a new run downloads and compiles again.
- **Memory.** A contained `lint` of gazebolang compiles llama.cpp and a large Rust tree; a Docker
  VM of 2 GB had a compiler killed at default parallelism. Give the VM more before a soak with
  three workloads, or set `CARGO_BUILD_JOBS` and `CMAKE_BUILD_PARALLEL_LEVEL`.
- **The release path is only partly proven.** `--hook-from release` was run against v0.125.0: the
  download and the SHA256SUMS check pass, and the build then stops with a message saying the
  release holds no `heph-hook` (that release predates the command check, and has no `linux-arm64`
  tarball at all, so an arm64 Docker daemon, such as this Mac's, cannot use it until a release that
  ships one). The source path is the proven one.
- **`test` and `e2e` are not proven by this test**: they need a database, a secret and a running
  app, which the test deliberately has none of. A contained run is given the database
  ([above](#the-database-a-contained-run-is-given)), and `e2e` still needs `BASE_URL` and the
  Playwright browsers.
