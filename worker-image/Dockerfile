# The base of a worker image: what every contained run needs whatever the repository is. Debian
# slim, git, the GitHub CLI, Node (the Claude Code CLI is an npm package), the Claude Code CLI at a
# pinned version, the command check (heph-hook) at the fixed path the executor asks for, and the
# load helper (heph-load, installed as `heph`) that the skills' `heph load -- COMMAND` runs.
#
# Build from the repository's root, which holds the Rust the command check is built from, with
# scripts/build-worker-image.sh, which gives the version below:
#   docker build -f worker-image/Dockerfile --build-arg HEPHAESTIUM_VERSION=0.99.1 -t heph-worker:0.99.1 .
#
# The image holds no credential of anyone's: no token, no git configuration, no login for the
# agent. The run passes in only what it names (by name, never in a command line), and the run's
# own directory is the one mount. See docs/worker-image.md.
#
# Pinned by digest, as control-plane/Dockerfile is, so the same source builds the same image.
# Raise them by hand: `docker buildx imagetools inspect <image>` prints the digest.
ARG DEBIAN=debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0
ARG NODE=node:24-trixie-slim@sha256:83079001d4ca6bf276035aa1c7b819b9542fc87a858a4fdc52ccc014bbf92143
# The Rust of the toolchain this repository builds with (rust-toolchain.toml), on Alpine, which
# links musl, so the command check is a static binary that runs in any Linux image.
ARG RUST=rust:1.99.1-alpine@sha256:44819b27be4c97b0e4d7203bd2e02c4820f97700211b6a37fb4c246a2de59383
ARG ALPINE=alpine:3.22@sha256:49340b346798875b5592e5d420241f2f9cfba5f47e62ebb1446a1b34734e898f

# Where the command check comes from: `source` builds it from this checkout (works before any
# release holds the version being run); `release` takes it from the release's tarball.
ARG HEPH_HOOK_FROM=source

# The version of the executor the worker runs (`executor --version`). The image's `heph-hook
# --version` must equal it, or the executor refuses every run. There is no default on purpose: an
# image built for no version would be refused by every executor.
ARG HEPHAESTIUM_VERSION

# The stages below make the command check and the load helper together: both are the release's own
# or both are built from this checkout.
# ---- the command check, built from this checkout -------------------------------------------
FROM ${RUST} AS hook-source
RUN apk add --no-cache git musl-dev
# The version a binary reports is compiled in from this variable (crates/executor/src/version.rs).
ARG HEPHAESTIUM_VERSION
RUN test -n "$HEPHAESTIUM_VERSION" || { echo "HEPHAESTIUM_VERSION is not set: build with scripts/build-worker-image.sh, which reads the executor's version" >&2; exit 1; }
ENV HEPHAESTIUM_VERSION=${HEPHAESTIUM_VERSION}
WORKDIR /src
# Not rust-toolchain.toml: the image's Rust is the one pinned above, and the file would make
# rustup fetch components this build does not use.
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY proto proto
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p executor --bin heph-hook -p heph --bin heph-load \
    && cp target/release/heph-hook /heph-hook \
    && cp target/release/heph-load /heph-load \
    && test "$(/heph-hook --version)" = "heph-hook ${HEPHAESTIUM_VERSION}" \
    && test "$(/heph-load --version)" = "heph-load ${HEPHAESTIUM_VERSION}"

# ---- the command check, taken from the release ---------------------------------------------
FROM ${ALPINE} AS hook-release
ARG TARGETARCH
ARG HEPHAESTIUM_VERSION
# The tarball is checked against the release's SHA256SUMS before anything is unpacked.
RUN set -eu; \
    test -n "$HEPHAESTIUM_VERSION" || { echo "HEPHAESTIUM_VERSION is not set" >&2; exit 1; }; \
    case "$TARGETARCH" in \
      arm64) p=linux-arm64 ;; \
      amd64) p=linux-x86_64 ;; \
      *) echo "no release is built for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    base=https://github.com/erinversfeldcodes/hephaestium/releases/download/v${HEPHAESTIUM_VERSION}; \
    name=heph-v${HEPHAESTIUM_VERSION}-${p}; \
    wget -q -O /tmp/SHA256SUMS "$base/SHA256SUMS"; \
    wget -q -O "/tmp/$name.tar.gz" "$base/$name.tar.gz"; \
    expected=$(awk -v f="$name.tar.gz" '$2 == f { print $1 }' /tmp/SHA256SUMS); \
    test -n "$expected" || { echo "SHA256SUMS does not list $name.tar.gz" >&2; exit 1; }; \
    echo "$expected  /tmp/$name.tar.gz" | sha256sum -c -; \
    tar -xzf "/tmp/$name.tar.gz" -C /tmp; \
    test -f "/tmp/$name/heph-hook" || { echo "the release v${HEPHAESTIUM_VERSION} holds no heph-hook for ${p} (a release before the command check shipped, or none for this architecture): build with HEPH_HOOK_FROM=source" >&2; exit 1; }; \
    test -f "/tmp/$name/heph-load" || { echo "the release v${HEPHAESTIUM_VERSION} holds no heph-load for ${p} (a release before the load helper shipped): build with HEPH_HOOK_FROM=source" >&2; exit 1; }; \
    install -m 0555 -o root -g root "/tmp/$name/heph-hook" /heph-hook; \
    install -m 0555 -o root -g root "/tmp/$name/heph-load" /heph-load; \
    test "$(/heph-hook --version)" = "heph-hook ${HEPHAESTIUM_VERSION}"; \
    test "$(/heph-load --version)" = "heph-load ${HEPHAESTIUM_VERSION}"

FROM hook-${HEPH_HOOK_FROM} AS hook

# ---- the GitHub CLI, a pinned release checked against a pinned hash -------------------------
# For the steps that read GitHub (the completeness judge reads the pull request, its checks and the
# ticket's comments with `gh`). The image holds no token and no `gh` configuration: the executor
# gives the read-only GH_TOKEN to the steps that are meant to have it.
FROM ${ALPINE} AS gh
ARG TARGETARCH
ARG GH_VERSION=2.106.1
ARG GH_SHA256_ARM64=b661012cb007e5bb27ddc95946c1a4280d266f93af0c99cae7623b7480b72024
ARG GH_SHA256_AMD64=1bbab1a7006c882dcfb729ea48dd592958b0a681b38da26692018f941955266d
RUN set -eu; \
    case "$TARGETARCH" in \
      arm64) a=arm64; sum=$GH_SHA256_ARM64 ;; \
      amd64) a=amd64; sum=$GH_SHA256_AMD64 ;; \
      *) echo "no pinned gh for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    name=gh_${GH_VERSION}_linux_${a}; \
    wget -q -O /tmp/gh.tgz "https://github.com/cli/cli/releases/download/v${GH_VERSION}/$name.tar.gz"; \
    echo "$sum  /tmp/gh.tgz" | sha256sum -c -; \
    mkdir /x /out; \
    tar -xzf /tmp/gh.tgz -C /x --strip-components=2 "$name/bin/gh"; \
    install -m 0555 -o root -g root /x/gh /out/gh

# ---- Node, from the official image: the same files, with no second installer to trust ------
FROM ${NODE} AS node

# ---- the worker image ----------------------------------------------------------------------
FROM ${DEBIAN}
ARG HEPHAESTIUM_VERSION
# The Claude Code the user's runs used (`claude --version`). Raise it deliberately.
ARG CLAUDE_CODE_VERSION=2.1.339

# git: the agent reads history and makes commits in its workspace (the host's git holds the
# credential that clones and pushes; the agent never has it). ca-certificates: https.
# procps: pkill and ps, which agent tooling reaches for.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates git procps \
    && rm -rf /var/lib/apt/lists/*

COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
    && node --version

# Claude Code, installed the documented way (`npm install -g @anthropic-ai/claude-code`) at one
# version. As root, so the files are root-owned and the run's user cannot change them.
RUN npm install -g "@anthropic-ai/claude-code@${CLAUDE_CODE_VERSION}" \
    && npm cache clean --force \
    && test "$(claude --version | cut -d' ' -f1)" = "${CLAUDE_CODE_VERSION}"

# The GitHub CLI: root-owned, no token, no configuration. It reads GH_TOKEN where a step is given
# one.
COPY --from=gh /out/gh /usr/local/bin/gh
RUN gh --version

# The command check: root-owned and read-only, at the path docs/isolation.md says.
COPY --from=hook --chmod=0555 --chown=root:root /heph-hook /usr/local/bin/heph-hook
RUN test "$(/usr/local/bin/heph-hook --version)" = "heph-hook ${HEPHAESTIUM_VERSION}"

# The load helper, and nothing else of `heph`: the skills tell a run to show a test under load with
# `heph load -- COMMAND`, so the helper is installed under that name. It does only `load`, and
# refuses every other command and flag, so a contained run gains no `heph worker`, `heph run` or
# anything that reaches the control plane or the code host. Root-owned and read-only.
COPY --from=hook --chmod=0555 --chown=root:root /heph-load /usr/local/bin/heph
RUN test "$(/usr/local/bin/heph --version)" = "heph-load ${HEPHAESTIUM_VERSION}"

# The run gives its own HOME (a directory inside the mounted run directory); there is no user
# of the run's uid in this image and no home for one. The agent updates itself nowhere: the
# version above is the version.
ENV DISABLE_AUTOUPDATER=1
# The source label ties the package to this repository. A workflow's token may create a package
# in the registry only through it: without it the first push is refused as "denied".
#
# The base label says which release of the base this is. An image a repository builds FROM this one
# inherits it, and the executor refuses a repository's image that lacks it or carries another
# release line (docs/worker-image.md, "A repository's own image").
LABEL dev.hephaestium.worker-base="${HEPHAESTIUM_VERSION}" \
      org.opencontainers.image.title="hephaestium worker image" \
      org.opencontainers.image.version="${HEPHAESTIUM_VERSION}" \
      org.opencontainers.image.source="https://github.com/erinversfeldcodes/hephaestium"
