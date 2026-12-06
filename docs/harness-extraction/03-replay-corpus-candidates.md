# Harness extraction, phase 0: replay corpus candidates

Written 2026-11-16 from a read-only pass over `~/thestacks`. Nothing in it was
changed. **Keep this file local and uncommitted:** it quotes ticket titles from a
repository whose tickets are not public.

## What was done

For each merge commit in the history, the first parent is taken as the base and
the difference against it as the reference change. A candidate has 2 to 25 changed
files, at most 1,500 changed lines, and touches a test file. A ticket is matched
from the merge subject or branch name (for example `merge: 362 give waiting its
own picture`), a commit trailer, or a number repeated in the branch's commits,
and counts only if a ticket file exists for it in `issues/`.

## What it found

| Measure | Count |
|---|---|
| Merge commits with two parents | 298 |
| Candidates by size and touching a test | 121 |
| Of those, matched to a ticket with a file on disk | 55 |
| Of those, the ticket has Technical Requirements and a Definition of Done | 55 |
| Of those, the merge adds at least one new test file | **24** |
| Of those, with no end-to-end test (runnable without a deployed stack) | **16** |

The 66 candidates with no ticket are mostly GitHub pull request merges, whose
numbers are a different namespace from the local ticket numbers. They could be
matched through the pull request's linked issue if the corpus needs to grow.

## What is thin

- **Stack coverage is skewed.** Of the 24 strict candidates, all but one touch
  Elixir or Elm (the exception touches none of the mapped stacks); none is Rust, Postgres-only or
  protobuf-only, and two touch Python.
  A corpus drawn from this pool measures how the harness does on Elixir and Elm
  work and says little about the other stacks.
- **8 of the 24 need a deployed stack** because their tests include
  end-to-end specs. Those cannot run in a sandbox without a preview environment.
- **Nothing has been run.** The test that makes a corpus entry usable, that the
  tests the merge added fail at the base commit and pass at the merge, is unchecked
  for every candidate.
- **31 more candidates** have a ticket and modify existing tests without adding a
  file. They are not in the list below. Each would need a person to say which of the
  modified tests proves the change.

## The 24 strict candidates

| Merge | Date | Ticket | Title | Files | Lines | New test files | Stacks |
|---|---|---|---|---|---|---|---|
| `5fa905f4f` | 2026-07-30 | 339 | Issue #339: The ISBN checksum VALIDATE aborts the deploy — and finds r | 14 | 1469 | 2 | elixir |
| `24dfd2f24` | 2026-07-30 | 334 | Issue #334: W4 child — Proto enums as closed Elixir types, with a cove | 7 | 923 | 1 | elixir |
| `5e0429d37` | 2026-07-30 | 329 | Issue #329: W3 child — Factories build only states production can prod | 17 | 739 | 1 | elixir |
| `128bcb48b` | 2026-07-30 | 327 | Issue #327: W3 child — Steerable vision seam; mocks out of the product | 17 | 704 | 1 | elixir |
| `abfaf0fb8` | 2026-07-31 | 359 | Issue #359: W6 child — The login token must not be downstream of an an | 9 | 1252 | 1 | e2e+elixir+elm |
| `830c0b3e9` | 2026-07-31 | 337 | Issue #337: The squawk gate passes without reading anything when migra | 11 | 634 | 1 | other |
| `31694fd56` | 2026-07-31 | 354 | Issue #354: The proto drift check fails the gate for local staleness i | 11 | 694 | 1 | elixir+python |
| `698901109` | 2026-07-31 | 349 | Issue #349: Vision request duration is measured and never exported | 5 | 422 | 1 | elixir |
| `ca23bd388` | 2026-07-31 | 344 | Issue #344: W5 child — Resolver failures stop masquerading as bad book | 19 | 1174 | 1 | elixir+elm+protobuf |
| `ac690a002` | 2026-08-01 | 362 | Issue #362: Loading is not empty — bounded requests and a connectivity | 15 | 1424 | 2 | elixir+elm |
| `f7304825d` | 2026-08-01 | 361 | Issue #361: W6 child — An authed request whose type forces 401 handlin | 14 | 1430 | 1 | elm |
| `b1cf4fbaa` | 2026-08-02 | 376 | Issue #376: A wrong merge is permanent, and two deliberate exclusions  | 10 | 1235 | 1 | elixir |
| `e7ecb6bc4` | 2026-08-02 | 350 | Issue #350: The vision client gives up 90 seconds before Modal does | 8 | 607 | 1 | elixir+python |
| `2c504f1d8` | 2026-08-02 | 373 | Issue #373: A reader who loses the confirmation email has no way back, | 17 | 1400 | 1 | elixir+elm |
| `b7e041c11` | 2026-08-18 | 420 | Issue #420: The book-to-shelf move leg | 10 | 1094 | 1 | e2e+elm |
| `a73c7bf03` | 2026-08-18 | 419 | Issue #419: Wire the format picker to its endpoint | 8 | 497 | 1 | e2e+elm |
| `f9e34519e` | 2026-08-18 | 421 | Issue #421: The shelf tells the truth after an overlay move | 8 | 739 | 1 | e2e+elm |
| `d04317a9b` | 2026-08-18 | 419 | Issue #419: Wire the format picker to its endpoint | 8 | 497 | 1 | e2e+elm |
| `bf5100bcd` | 2026-08-18 | 411 | Issue #411: Platform FAQ page (US-15.4.1) | 12 | 931 | 1 | elm |
| `0c6d7e461` | 2026-08-19 | 441 | Issue #441: Settings renders the server's account, not the login-time  | 12 | 892 | 1 | e2e+elixir+elm |
| `b5f3b2d1f` | 2026-08-19 | 440 | Issue #440: An admin session can be ended on purpose | 9 | 670 | 1 | e2e+elm |
| `b7c6a20e1` | 2026-08-19 | 439 | Issue #439: Consents gate what they say they gate | 10 | 311 | 1 | elixir+elm |
| `640c12602` | 2026-08-19 | 418 | Issue #418: The GDPR export is generated and then discarded — right-to | 21 | 1069 | 2 | elixir |
| `67b2dceb4` | 2026-11-06 | 401 | Issue #401: [EPIC] Campaign2 Wave 3 — Ladder climb: the production-eff | 9 | 1211 | 2 | e2e+elm |

## Proposed next steps

1. Check the 16 without end-to-end tests: build the base commit and run the
   tests the merge added in a scratch clone, and keep those that fail then pass.
2. Decide where the corpus lives. It quotes ticket text and diffs from a repository
   whose licence reserves all rights, so it should be a private repository or stay
   local, and not Hephaestium or Athenaeum.
3. If the surviving set is under about 20, widen it from the 31 relaxed candidates and
   the pull request merges, and say plainly which stacks it does not cover.
