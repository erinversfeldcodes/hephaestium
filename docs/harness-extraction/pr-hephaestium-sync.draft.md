Closes #12

## Goal

Add `heph sync`, which makes a repository's vendored skills match its lock, checks that they have not drifted, and moves the pin to a newer release.

## Approach

- `heph sync [--lock PATH]` reads `.athenaeum/lock.toml`, fetches the source at the pinned tag with `git`, and refuses if the tag now points at a different commit than the lock records.
- Each skill the lock names is vendored in `.athenaeum/skills/<name>/`, and linked for `claude-code` by a relative link at `.claude/skills/<name>`. A vendored skill the lock no longer names is removed with its link; only links into the vendored skills are ever removed.
- **Sync never overwrites what it did not create.** Everything is compared before anything is written, so a refusal leaves the repository as it was. This matters for The Stacks, which holds real copies of several skills in `.claude/skills`.
- `--check` changes nothing and exits 1 listing each difference: missing, modified, extra, not linked, stale link or blocked.
- `--update [TAG]` moves the pin to TAG or the latest release, compared by version number so v0.10.0 beats v0.2.0, rewrites `rev` and `commit` keeping the lock's comments, and then syncs. The lock is written only after the sync succeeds.
- Exit 0 on success, 1 when `--check` finds a difference, 2 for a command line that cannot be understood, 3 when it could not be synced.
- Schema validation moved into a module shared by the manifest and the lock, and `heph` now reads the lock through Athenaeum's lock contract, pinned at `v0.7.0`. New dependency: `toml_edit`, so a lock can be rewritten without losing its comments. Decisions recorded as ADR-0013.

## Verification

- Red first: against a binary with no `sync` command, 19 of 20 sync tests failed on their assertions. The 20th, the usage-error test, passed because every `sync` command was a usage error. The lock conformance tests failed against a stub. Both are in the first commit, ahead of the implementation.
- Green: 76 tests pass across the crate, including all 16 of the lock cases from `v0.7.0`, each judged as it states. Format and pedantic lints are clean.
- The tests use a real git repository with real tags, fetched through a `file://` URL, so nothing needs a network and the runner's own git configuration cannot change a result.
- Mutation probes, each breaking one behaviour and restoring the source: accepting a moved tag, overwriting a blocked link, writing absolute links, ignoring hand edits, comparing tags as text, never removing extra skills, treating any symlink as stale, letting `--check` repair, writing the lock before a conflict is found, and dropping the lock's comments. All ten made a test fail.
- End to end, in a scratch directory against the real Athenaeum repository at `v0.7.0`: `--check` listed 8 differences and exited 1; `sync` installed and linked the four skills; `--check` then reported `up to date`; `--update` resolved the latest release to `v0.7.0`.
- Not run: the release build and the Linux musl build with `toml_edit`, which run in this pull request's `artifacts` jobs.

## Out of scope

- A scheduled workflow that opens a pull request when a new Athenaeum release appears.
- Agent runtimes other than Claude Code.
- Hashing the vendored copies in the lock, which would let `--check` run offline. ADR-0013 records the trade.
