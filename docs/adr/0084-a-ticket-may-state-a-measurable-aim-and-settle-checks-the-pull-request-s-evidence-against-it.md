# 0084. A ticket may state a measurable aim, and settle checks the pull request's evidence against it

## Status

Accepted

## Context

On gazebolang #104 (pull request #106) the ticket's aim was to stop the preview running out of memory. The pull request's own preview run showed the peak resident size unchanged: 403.5 MB against 399 to 405 MB before the change. Nothing compared the result with the aim. Settle treated each check as red or green, and [ADR 0082](0082-a-deployed-app-that-runs-out-of-memory-under-its-own-suite-is-revised-for-not-handed-over.md) read the preview's memory report only to tell whose machine ran out of memory.

## Decision

- **Where the aim is.** A ticket may state one aim in its text, under a heading `Aim` (any level, any case, with or without a colon, not inside a code fence), as labelled lines, each optionally a bullet:
  - `Direction`: `down`, `up`, `at most N` or `at least N`, with N a number.
  - `Read from`: `check <name>`, the name of a check as the code host lists it, or `file <path>`, a path inside the repository.
  - `Pattern`: a regular expression with a capture named `figure`, at most 300 characters. The last match in what the source printed is the figure, with commas taken out.
  - `Figure`: a name for the comment. Optional.
  - `Margin`: the least change, in the figure's unit, that counts as a move. Optional, default zero.
  
  The worked example is gazebolang's:

  ```
  ## Aim

  - Figure: the preview's peak resident memory (kB)
  - Direction: down
  - Read from: check `E2E suite against preview`
  - Pattern: `Peak VmRSS: (?<figure>[0-9.,]+) kB`
  - Margin: 5000
  ```

  The pattern is the ticket's, not the repository's: the manifest's schema is an external release, as [ADR 0071](0071-a-ticket-may-name-the-paths-it-may-change-and-a-push-outside-them-is-refused.md) found for the list of paths, and a repository whose check prints another line writes another pattern. Nothing in the reading is specific to one repository.
- **A malformed aim is refused.** A heading that is there and cannot be used (an unknown label or one given twice, a missing direction, source or pattern, a direction that is not one of the four, a pattern that is not a regular expression or has no `figure` capture, a margin below zero, a file outside the repository, the heading twice) is never read as no aim. Intake does not start the ticket and says what is wrong, as it does for a ticket it cannot build; the ticket stays approved and starts when the aim is put right. A malformed aim that reaches settle anyway (a stored workload) is said on the pull request as could not be read.
- **Read once approved.** The aim is read from the ticket text stored in the workload, which is the text the person approved. No contract field is added.
- **Settle says what the figure did, once for each head.** When the check the aim names has finished on the pull request's head (or, for a file, at once), settle reads the figure from the check's log, and from its title and summary where the log gives none, and from the base branch's newest finished run of the same check, and records on the pull request one of:
  - **moved as intended**: for `down` and `up`, the figure changed in the direction by at least the margin; for `at most` and `at least`, the figure after is within the limit. A figure that did not change is never a move.
  - **did not move**: the figure was read and the aim is not met.
  - **could not be read**: a source that is not there, a log that cannot be fetched, no match, a capture that is not a number, or, for a direction, no figure before. It is said plainly with the reason and is never treated as met.
  
  A limit is judged on the figure after alone, so a base that cannot be read changes nothing for it. A check that has not finished is waited for and nothing is said. A check that is absent while every other check has finished is said as could not be read. The record is kept on the workload by head commit and is claimed before the comment is written and given back if it cannot be, so a head is said once and a comment that failed is tried again.
- **A figure that did not move is a finding for the run, and does not block a merge.** Settle's verdict is what it was. When the pull request is revised for a failed check or a review, the revision's failures carry one more entry, `aim: the ticket's figure`, with result `did_not_move` and the sentence recorded, which says to measure why before changing more and either change the approach to the same outcome or say with the figures why it cannot be met. This is the way [ADR 0082](0082-a-deployed-app-that-runs-out-of-memory-under-its-own-suite-is-revised-for-not-handed-over.md) hands the memory report to the run. A revision made only because the base moved has no failure to answer and is not given one.
- **A ticket with no aim is unchanged.** It is not looked at, nothing is said and nothing is kept.

## Consequences

- The gazebolang case is said on the pull request: the preview's peak moved from 399000 to 403500 kB, which did not move down by at least the margin, and the aim is not met, whichever way the check ended.
- A margin is the ticket writer's judgement of the noise in a figure. Without one, any fall counts as a move.
- A figure whose check runs only after the others have finished, in a chained workflow, may be said as could not be read before it exists. The head is not said again.
- A source that is a build artifact the code host stores, and not a log or a committed file, is not read: it needs a way to download it that the code host seam does not have. A repository can print the figure in the check's log, which is read.
- A pull request opened before a revision's push has its own head, so the aim is said again for the new head.
