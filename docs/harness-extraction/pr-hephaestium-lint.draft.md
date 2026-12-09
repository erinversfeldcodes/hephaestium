Closes #10

## Goal

Add `heph lint`, which runs the lint commands of the components a change touches, from the manifest, and reports each as a gate result. It replaces the near-identical per-language lint hooks a repository would otherwise carry.

## Approach

- `heph lint [--manifest PATH] [--changed PATH]... [--timeout-seconds N]` runs each command in `components.*.lint` from the component's `root`, under the toolchain wrapper.
- With `--changed`, only components whose `paths` match a changed file are linted. Without it, every component is.
- Each command ends as a gate result on one line of stdout, in order, with `gate` set to `lint:<component>:<n>` (n from 1). It reuses the gate runner, so it gets the same process group, cleanup and schema.
- Every command runs even when an earlier one fails, so one run reports every finding. Exit 0 if all passed, 1 if any failed or timed out, 3 if linting could not be run, which includes a component whose `root` is not a directory. Every root is checked before any command runs.
- The manifest gives a component's commands no timeout, so each gets 900 seconds by default, overridable with `--timeout-seconds`. That default is a guess; the real fix is a timeout in the manifest, which is a schema change for Athenaeum.
- The manifest model now includes components, and the glob matcher is shared with `gate run`. Decisions recorded as ADR-0012.

## Verification

- Red first: against a binary with no `lint` command, 12 of 13 tests failed on their assertions. The 13th, the usage-error test, passed because every `lint` command was a usage error. The tests are their own commit, ahead of the implementation.
- Green: 13 lint tests pass alongside the existing ones. Format and pedantic lints are clean. Every result in the tests is validated against the pinned gate result schema.
- Mutation probes, each breaking one behaviour and restoring the source: linting every component whatever changed, running from the repository root, stopping at the first failure, ignoring `--timeout-seconds`, and numbering from zero. All five made tests fail.
- Not run: the release build on both platforms, which runs in this pull request's `artifacts` jobs. No new dependencies.

## Out of scope

- `heph test`, which is the same for `components.*.test`, and `heph sync`.
- A timeout in the manifest.
- Parsing linter output: a caller learns that a component failed, not what the linter found. The output is on stderr.
