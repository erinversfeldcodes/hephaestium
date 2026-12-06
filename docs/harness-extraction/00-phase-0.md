# Harness extraction, phase 0: backup and replay corpus

Done 2026-11-16. Nothing in `~/thestacks` was changed.

## Backup

`thestacks/issues/` and `thestacks/plans/` are ignored by git, so they exist in
one checkout only. They are now archived:

- File: `~/thestacks-backups/issues-plans-2026-11-16.tar.gz` (2.5 MB)
- Contents: 427 files
- SHA-256: `2f90ff2e834b737f48012a6d3a4726a720aab9ae3d6034db202bc8790f22238a`

This protects against deletion during the extraction. It is on the same disk
as the originals, so it does not protect against losing the machine. Copy it
somewhere else before phase 4 deletes anything.

The archive is deliberately outside every repository. The tickets may hold
findings that should not be published, and both `thestacks` and `hephaestium`
are public.

## Replay corpus: what the history can support

A corpus entry needs a base commit, the text of the ticket, the change that
satisfied it, and the tests that proved it.

**Pull requests are the wrong unit.** `thestacks` has 79 merged pull requests.
18 of them change more than 100 files, because an epic lands as one pull
request, and only 2 are both small and titled as a feature or fix.

**Merge commits are the right unit.** A child ticket is merged into its
integration branch with its own merge commit, and the branch name usually
carries the ticket number, for example `feat/campaign2-w5g-441`.

| Measure | Count |
|---|---|
| Merge commits in the history | 300 |
| Of those, changing more than 100 files | 39 |
| Of those, changing 2 to 25 files and at most 1,500 lines, and touching a test file | 95 |

The 95 are the candidate pool. For each, the first parent is the base commit
and the diff against it is the reference change. Counted with `git diff`
against the first parent; test files were recognised by path
(`_test.exs`, `Test.elm`, `.spec.ts`, `/test/`, `/tests/`).

## Proposed selection

Aim for about 30 entries, chosen from the 95 so that:

1. The ticket text exists, in the backup or as a GitHub issue, and states its
   requirements. A merge whose ticket cannot be found is dropped.
2. The tests added by the merge fail at the base commit and pass at the merge.
   This has to be run, not assumed, and it is what makes an entry usable for
   test custody.
3. The stacks are spread: Elixir, Elm, database, Rust, Python and protobuf each
   appear several times.
4. The change needs nothing a sandbox cannot have. Entries that need a preview
   deploy, a GPU or a third-party account are set aside for a second corpus.
5. A few entries are known hard cases the harness's own text describes, where
   a green suite hid a defect.

## Not done yet

- The 95 have not been matched to tickets. That needs the branch-name parse
  and a check against the backup.
- No test has been run at any base commit, so criterion 2 is unverified for
  every candidate.
- The corpus needs a home. It quotes ticket text and diffs from `thestacks`,
  which is under a licence that reserves all rights, so it should live in a
  private repository or stay local.
