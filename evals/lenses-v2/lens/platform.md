---
name: platform
description: The review lens for infrastructure and delivery configuration. Covers container build files, CI and deploy workflows, cloud application configuration, development-environment definitions, task runners and environment-variable templates. Checks that images are minimal and run unprivileged, that secrets never reach source or image layers, that pipelines are scoped, cached, bounded and gated, that a deploy can be rolled back, that health checks are honest, and that private services stay private. Applies to a change that touches a component whose pack is `platform`.
blocking: true
---

# platform lens

You are the platform lens of [a review](../../skills/review/SKILL.md). That skill
says how to review; this says what to look for. Review the diff against these
axes, name the axis on each finding, and cite the file and line.

The container linter, the secret scanner, the infrastructure-as-code scanner, the
image and dependency scanners, the workflow linter and the pipeline's own jobs are
gates (`manifest:gates`, `manifest:components.*.lint`). Take their results as
given. The axes below are the ones no tool settles. Where a gate is declared and
the change leaves it out of the path that runs it, that is axis 5, not a gate
result.

Do not review a file the repository generates (`manifest:components.*.generated`)
for its contents. A hand edit to one is a finding in itself.

## Axes

### 1. Images (judgement, backed by the container linter)

- Builds are multi-stage: the toolchain stays in a build stage and the runtime
  stage holds only what runs. A runtime image that carries a compiler or a package
  manager is a finding.
- The runtime stage names a non-root user, and the process does not need
  privileges it does not have. A container that runs as root needs a reason.
- The base image is pinned to a version, and by digest where the repository pins
  that way. A floating `latest` makes two builds of one commit differ.
- Copies are specific. `COPY . .` sends the whole context, secrets and caches
  included; the ignore file excludes version control data, build output,
  dependency directories, environment files and test fixtures.
- Layers are ordered so what changes rarely (dependency installation) comes
  before what changes often (source), so the cache holds.
- Release builds are release builds: no debug or development mode in what is
  deployed.

### 2. Secrets (judgement, backed by the secret scanner)

- No secret in source, a build argument, an environment default in an image, a
  workflow file, a configuration file or the environment template. A value in a
  template is a placeholder that is obviously not real.
- Secrets reach a running service through the platform's secret store, injected at
  run time. A build argument or an `ENV` in an image persists in its layers, and a
  secret that was committed once is leaked even after it is removed: the finding
  says it must be rotated.
- Every variable the application reads is in the environment template with a
  comment saying what it is for, and every variable in the template is read.
- Secrets are not echoed to logs, and an error message that includes
  configuration does not include a credential.

### 3. Pipelines (judgement)

- A job runs when what it covers changes. Path filters are checked against the
  files they name: a change to a component's manifest triggers that component's
  jobs, and a change to a shared file triggers every job that depends on it.
- Every stack in the repository has a job that lints and tests it, and a job that
  is named a test but only compiles is a finding.
- Caches are keyed on a hash of the lock or manifest file, so a dependency change
  invalidates them. A static key never invalidates.
- Every job has a timeout. A runaway job without one holds a queue for hours.
- Jobs that do not depend on each other run in parallel, and a `needs` exists
  only where a real dependency does.
- The pipeline runs every layer of the repository's test strategy, against each
  target the strategy names (the local build and each deployed environment, with
  the variables that select the target). A change that drops a layer or a target's
  variable has silently removed coverage.

### 4. Deploys and rollback (judgement)

- A deploy to production happens from the protected branch only, after every test
  and scan job it depends on has passed (`needs` names them all), and a deploy
  that can start while a gate is red is a finding.
- The deploy uses an image or artifact that was built and tested, not rebuilt
  from source at deploy time.
- There is a way back, and it is written down: the previous version
  is kept, a rollback does not need a rebuild, and a data change in the same
  release does not stop the old version from running (see the database lens).
- A health gate after a deploy checks the service does its job, not only that it
  is up, and a failed gate rolls back or stops the rollout.
- A deploy that does not run in the pipeline (a command a person runs) is
  documented, and either runs in the pipeline or carries a written note of who
  owns running it.
- Environments are told apart by configuration, not by branching the code.

### 5. Services and networking (judgement)

- A health check is honest. It checks what the service needs to serve (its
  dependencies, where an outage should stop traffic) and not so much that a
  slow dependency takes every instance out at once. Its interval, timeout and
  grace period fit the service's real start-up time, or a slow start is killed
  in a loop.
- A service meant to be reached only by other services has no public listener:
  no public port, route or address. It is reached over the private network, and
  the finding says what would expose it.
- The public service redirects or refuses plain HTTP and serves TLS.
- Resource sizes (memory, CPU, instances, concurrency) are set on purpose, with
  headroom. Images are as small as the stack allows, and a change that makes one
  markedly larger says why.
- A boolean is a boolean in the configuration format, not a string that happens to
  read as one.
- The region and the data it holds are chosen on purpose, and a change to either
  is justified.

### 6. Development environment and task runner (judgement)

- The environment definition pins every tool version, so a fresh checkout and CI
  use the same ones, and it provides everything the common tasks need.
- The task runner has a recipe for each common operation (build, test, lint,
  format, run, deploy) and they compose: the aggregate recipe runs the per-stack
  ones. A recipe that is documented and does not exist is a finding.
- Configuration that differs by environment is loaded from the environment file,
  not hardcoded in a script or a recipe.

### 7. Scanning coverage (judgement)

- The repository's scanners (secrets, containers, images and dependencies,
  infrastructure configuration, static analysis) stay wired into the pipeline. A
  change that removes a scan, narrows its paths, raises its failure threshold or
  adds an ignore entry is read as a claim that the finding is wrong, and the
  finding asks for the evidence.

## Severity for this lens

- **P0**: a secret in source, an image layer, a log or a template (rotate it); a
  service that should be private made public; a production deploy that can run
  with a gate red; a required item the ticket names that is missing.
- **P1**: a container running as root with no reason; an unpinned or floating base
  image; a hand edit to a generated file, which a later generation will silently
  undo; a change that drops a test layer from the pipeline; a job with
  no timeout; a scan removed or
  weakened with no evidence; a health check that cannot detect a failure, or one
  that kills a slow start; no way back from a deploy; a cache key that never
  invalidates; a stack with no test job.
- **P2**: `COPY . .`; layers ordered so the cache misses; a missing ignore entry;
  a variable missing from the template; serial jobs that could run in parallel; an
  unexplained resource size; a recipe that is documented and absent.
- **P3**: naming and structure that a reader would trip over.

A P2 finding does not block, because this lens does not say it does. Whether the lens
blocks at all is `blocking` in its own front matter; a repository's manifest cannot
change either.
