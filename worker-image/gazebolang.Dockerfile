# The worker image for erinversfeldcodes/gazebolang: the base (worker-image/Dockerfile) and the
# toolchain that repository's gates and tests need. Build it with scripts/build-worker-image.sh,
# which builds the base first and names it in BASE:
#   docker build -f worker-image/gazebolang.Dockerfile --build-arg BASE=heph-worker:0.99.1 \
#     -t heph-worker-gazebolang:0.99.1 worker-image
#
# What it holds, and why (read from gazebolang's .athenaeum/manifest.toml, justfile,
# rust-toolchain.toml, .cargo/config.toml, .github/workflows):
#   Rust 1.99.1 with rustfmt, clippy and the wasm32-unknown-unknown target
#                   rust-toolchain.toml; `just fmt-check` and both halves of `just lint`.
#   just            the gates are `just fmt-check`, `just lint`, `just test`.
#   cargo-nextest   `just test` is `cargo nextest run`.
#   cargo-deny      deny.toml; CI's audit workflow. Not a manifest gate, kept because a change
#                   to Cargo.lock is checked by it.
#   cargo-audit     the same workflow's RustSec check.
#   gcc, g++, make, cmake, mold, pkg-config, clang, libclang
#                   .cargo/config.toml links with `-fuse-ld=mold` on Linux, aws-lc-sys and
#                   llama-cpp-sys-2 need cmake and a C++ compiler, llama-cpp-sys-2's bindgen
#                   loads libclang (found when `just lint` first ran in this image without it),
#                   and the C in sqlite and ring needs a compiler.
#   Node 24         from the base image: the editor package and the end-to-end specs. CI
#                   uses Node 24; the repository names no other version.
#
# What it leaves out, because no gate or test of the manifest runs it:
#   Playwright browsers   only the `e2e` gate needs them, and that gate needs the app running
#                         against a database and a bucket, which a contained run is not given.
#                         Add `npx playwright install --with-deps chromium` here when it is.
#   sqlx-cli              only `just db-migrate`, which needs a database.
#   cargo-leptos          only `just dev` and `just build-release`; the gates do not build the site.
#   docker, psql          the stack's services come from the runtime, not from inside a run.
#
# The toolchain is in /usr/local/rustup and /usr/local/cargo/bin, root-owned. CARGO_HOME is not
# set, so cargo's registry and git cache go to the run's own HOME (a directory of the mounted run
# directory, which the run gives), where the run's user can write, and are shared by that run's
# commands.
# No usable default on purpose: a build without BASE fails on this name, which says what to do.
ARG BASE=heph-worker:set-BASE-with-build-arg
ARG RUST=rust:1.99.1-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7
ARG ALPINE=alpine:3.22@sha256:49340b346798875b5592e5d420241f2f9cfba5f47e62ebb1446a1b34734e898f

# ---- the toolchain: the official image's Rust, plus the components and the target ---------
FROM ${RUST} AS rust
RUN rustup component add rustfmt clippy \
    && rustup target add wasm32-unknown-unknown \
    && rustc --version && cargo fmt --version && cargo clippy --version

# ---- the tools, each a pinned release checked against a pinned hash -----------------------
FROM ${ALPINE} AS tools
ARG TARGETARCH
ARG JUST_VERSION=1.59.0
ARG NEXTEST_VERSION=0.9.152
ARG DENY_VERSION=0.22.3
ARG AUDIT_VERSION=0.23.0
ARG JUST_SHA256_ARM64=23871b1702bfd550fb5f901778fd4290ecf2ee034a45a889fbe96d89b188086d
ARG JUST_SHA256_AMD64=409044617b6f06517c1035e55ca38c8c856ff8b650e41bc2aa1ef82d5903a23e
ARG NEXTEST_SHA256_ARM64=ca1f81a5b86533eb45ab97e0064aa88e925e53aab9a698ca6331a7cad1f85f07
ARG NEXTEST_SHA256_AMD64=d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a
ARG DENY_SHA256_ARM64=7058ed596d0c395c793f8b9da2a5f9c1701bcf80988bead0e3774b30fc15b68d
ARG DENY_SHA256_AMD64=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
ARG AUDIT_SHA256_ARM64=00eff3158429b9629abe8748e971f29f99ee53d4cff54a25072cbb15167bdda8
ARG AUDIT_SHA256_AMD64=b77993532b253fcbf550996d7716465ec3d734d4e74e7f87bfb65a19add0fb59
RUN set -eu; \
    case "$TARGETARCH" in \
      arm64) a=aarch64; j=$JUST_SHA256_ARM64; n=$NEXTEST_SHA256_ARM64; d=$DENY_SHA256_ARM64; u=$AUDIT_SHA256_ARM64 ;; \
      amd64) a=x86_64;  j=$JUST_SHA256_AMD64; n=$NEXTEST_SHA256_AMD64; d=$DENY_SHA256_AMD64; u=$AUDIT_SHA256_AMD64 ;; \
      *) echo "no pinned tools for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    gh=https://github.com; \
    fetch() { wget -q -O "/tmp/$3" "$1"; echo "$2  /tmp/$3" | sha256sum -c -; }; \
    fetch "$gh/casey/just/releases/download/${JUST_VERSION}/just-${JUST_VERSION}-${a}-unknown-linux-musl.tar.gz" "$j" just.tgz; \
    fetch "$gh/nextest-rs/nextest/releases/download/cargo-nextest-${NEXTEST_VERSION}/cargo-nextest-${NEXTEST_VERSION}-${a}-unknown-linux-gnu.tar.gz" "$n" nextest.tgz; \
    fetch "$gh/EmbarkStudios/cargo-deny/releases/download/${DENY_VERSION}/cargo-deny-${DENY_VERSION}-${a}-unknown-linux-musl.tar.gz" "$d" deny.tgz; \
    fetch "$gh/rustsec/rustsec/releases/download/cargo-audit%2Fv${AUDIT_VERSION}/cargo-audit-${a}-unknown-linux-gnu-v${AUDIT_VERSION}.tgz" "$u" audit.tgz; \
    mkdir /out /x; \
    tar -xzf /tmp/just.tgz -C /x just && install -m 0555 /x/just /out/just; \
    tar -xzf /tmp/nextest.tgz -C /x cargo-nextest && install -m 0555 /x/cargo-nextest /out/cargo-nextest; \
    tar -xzf /tmp/deny.tgz -C /x --strip-components=1 "cargo-deny-${DENY_VERSION}-${a}-unknown-linux-musl/cargo-deny" && install -m 0555 /x/cargo-deny /out/cargo-deny; \
    tar -xzf /tmp/audit.tgz -C /x --strip-components=1 "cargo-audit-${a}-unknown-linux-gnu-v${AUDIT_VERSION}/cargo-audit" && install -m 0555 /x/cargo-audit /out/cargo-audit

# ---- the image ----------------------------------------------------------------------------
FROM ${BASE}
# Tools of the build: a C and C++ compiler, cmake, the mold linker, pkg-config, and clang with
# libclang (llama-cpp-sys-2's build script runs bindgen, which loads libclang; clang is also what
# compiles C for the wasm32 target).
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential clang cmake libclang-dev mold pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY --from=rust /usr/local/rustup /usr/local/rustup
COPY --from=rust /usr/local/cargo/bin /usr/local/cargo/bin
COPY --from=tools /out/just /usr/local/bin/just
COPY --from=tools /out/cargo-nextest /out/cargo-deny /out/cargo-audit /usr/local/cargo/bin/

# PATH is the image's: the executor passes the run's variables by name and not PATH.
ENV RUSTUP_HOME=/usr/local/rustup \
    PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

# Each tool must run, as whoever starts the container, or the build fails here and not in a run.
RUN rustc --version && cargo --version && cargo fmt --version && cargo clippy --version \
    && just --version && cargo nextest --version && cargo deny --version && cargo audit --version \
    && node --version && git --version && rustup target list --installed | grep -qx wasm32-unknown-unknown
