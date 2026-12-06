Closes #12

## Goal

Define version 0 of the lock, the file in which a managed repository pins the Athenaeum revision it uses and says which skills it takes, as the third contract in Athenaeum. `heph sync` is graded against it.

## Approach

- `contracts/lock/schema.json` is a JSON Schema for a TOML lock: the source (a git URL), the release tag, the full commit the tag resolved to, the skills taken, and the agent runtimes they are linked for.
- **What makes it a pin:** `rev` is a release tag and never a branch, and `commit` is forty lower-case hexadecimal digits, so a tag that is later moved to a different commit no longer matches and an abbreviation is refused.
- Skills are unique lower-case slugs and there is at least one. An unknown key is an error.
- 3 locks that must be accepted and 13 that must be rejected, each stating the one rule it breaks on its first line, as the manifest's do.
- `scripts/check-cases.sh lock` grades the schema against them, and the `contracts` CI job gains a third leg. The crate exposes `athenaeum::lock::{SCHEMA, EXAMPLE, CASES}` and reuses the manifest's case type, since both are TOML.

## Verification

- Red first: before the schema existed the lock check exited 1 with `contracts/lock/schema.json does not exist, so no case can be graded`, and the crate tests failed on their assertions against a stub. Each is its own commit, ahead of what satisfies it. A path typo in my first version of the crate tests was found and fixed before the red commit.
- Green: `lock: 3 accepted, 13 rejected for the reason each states`; the manifest and gate result checks still pass; `cargo test` passes 5 tests for each of the three contracts. Format and pedantic lints are clean.
- The check was shown failing when each of four rules was removed from the schema, then restored: `uniqueItems` on skills, `pattern` on commit, `pattern` on rev, and `minItems` on skills.
- `actionlint`, `shellcheck` and the link check are clean.
- Not run: the new `contracts (lock)` leg on a runner.

## Out of scope

- The sync command. `heph sync` is the next ticket in Hephaestium.
- Where vendored skills are placed in a repository.
