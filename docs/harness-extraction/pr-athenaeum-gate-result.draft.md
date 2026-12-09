Closes #10

## Goal

Define version 0 of the gate result, what a gate reports when it is run, as the second contract in Athenaeum, so that whatever runs a gate and whatever reads its answer agree on what it says.

## Approach

- `contracts/gate-result/schema.json` is a JSON Schema. A result has a gate name, an outcome (`passed`, `failed`, `timed_out` or `skipped`), the command that ran, an exit code, a duration, a reason where one is needed, and the gate's own report when it gave one.
- The outcome decides which other fields must be present, so a result cannot contradict itself: `passed` has exit code 0, `failed` has a non-zero one, `timed_out` has none, and `skipped` has a reason and none.
- An unknown key is an error and a command is a list of arguments, as in the manifest.
- 5 results that must be accepted and 12 that must be rejected, each stating the one rule it breaks. JSON has no comments, so a rejected case states its rule in a file beside it with the extension `.violates`.
- `scripts/check-manifest-cases.sh` is now `scripts/check-cases.sh <contract>`, so the manifest and the gate result share one grader. The `manifest` CI job became `contracts`, with one leg per contract. The job name is part of the required check's dependencies, not of the ruleset, so nothing there needs changing.
- The crate exposes `athenaeum::gate_result::{SCHEMA, EXAMPLE, CASES}`. The `Expectation` type moved to the crate root so both contracts share it; `athenaeum::manifest::Expectation` still works.

## Verification

- Red first: before the schema existed the gate result check exited 1 with `contracts/gate-result/schema.json does not exist, so no case can be graded`, and the crate tests failed on their assertions against a stub. Both are their own commits, ahead of what satisfies them.
- Green: `manifest: 2 accepted, 13 rejected for the reason each states` and `gate-result: 5 accepted, 12 rejected for the reason each states`. `cargo test`: 5 tests for each contract pass. Format and pedantic lints are clean.
- The check was shown failing four ways, then restored: with the rule that a failed gate has a non-zero exit removed from the schema; with `additionalProperties` removed; on a case with no `.violates` file; and on a `.violates` file with no case.
- The build was shown failing, naming the case, on a case with no `.violates` file and on one stating `one two three`.
- `actionlint`, `shellcheck`, the skills check and the link check are clean.
- Not run: the new `contracts` matrix on a runner.

## A finding worth keeping

The first version stated "exit code absent" with a `false` subschema. The reference validator (`check-jsonschema`) reported that error at the path of the object, not of `exit_code`, which the Rust validator `heph` uses would not. The case caught the disagreement. The rule is now `not` with `required`, which both report at the object, and `contracts/README.md` records the quirk.

## Out of scope

- The runner. `heph gate run` is the next ticket and will be graded against these cases.
- Which gates apply to which changes. That is the manifest's `when_paths`.
