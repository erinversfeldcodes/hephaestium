# 0075. A release publishes the worker images, from a workflow of its own

## Status

Accepted. Builds on [0074](0074-a-release-generates-its-own-gate-report-from-the-latest-main-within-a-budget.md), which makes the release without a person.

## Context

A release published the `heph` and executor binaries, but the worker images were built on a person's laptop (about 25 minutes cold) and tagged by hand with the executor's version. A worker could not start from a release alone, and an image could drift from the release it had to match: the executor refuses a run when the image's `heph-hook` is another version.

## Decision

- **A workflow of its own.** `.github/workflows/worker-images.yml` builds and pushes the images after the release is published, so a failed image build cannot undo or block the release. It only appends to the release notes.
- **It starts when the release run completes.** `release.yml` makes the release with the default token, and an event made with that token starts no other workflow, so `release: published` would never fire. The workflow starts on the `release` workflow's completion on main, takes the latest release and stops when the notes already hold its section; a run by hand (`version`) builds a named release and is the first run for a release that exists.
- **Built where it runs, tested before it is pushed.** Each architecture is built on its own runner (`ubuntu-latest`, `ubuntu-24.04-arm`) with `scripts/build-worker-image.sh --hook-from release`, so the hook is the release's own, checked against `SHA256SUMS`, and its version equals the executor's. `scripts/test-worker-image.sh --skip-build` runs against each image, and only images that passed are kept for the push job. A failing check publishes nothing.
- **Pushed by one job.** The push job alone has `packages: write` and `contents: write`, logs in to `ghcr.io` with the job's token in the one step that pushes, pushes one image per architecture, joins them into a multi-architecture manifest under the version tag (never `latest`), and writes each digest into the release notes. The images hold no credential and no configuration.
- **The shape is checked.** `scripts/check-worker-images-workflow.sh`, run by CI with `scripts/test-check-worker-images-workflow.sh`, refuses a workflow that pushes without the test, gives write permissions outside the push job, logs in outside the push step, uses an unpinned action, tags `latest` or has a job without a timeout.

## Consequences

- A worker starts from `ghcr.io/erinversfeldcodes/heph-worker-gazebolang:<version>` and nothing is built locally. `build-worker-image.sh` stays for a candidate.
- A package on the registry is private when created: a person makes each package public once, after the first publication.
- Two extra tags per image (`<version>-amd64`, `<version>-arm64`) exist because the manifest is made from the pushed per-architecture images.
- The images are built from the sources of the commit the workflow runs from, not of the release's tag; only the hook is the release's.
