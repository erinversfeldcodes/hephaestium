# 0055. Later fixes are found in commit messages and bug tickets and linked to the run that delivered the change

## Status

Accepted

## Context

A run is judged when it ends: its gates, its reviews, the verdict on its ticket. What happens to the change after that is the better measure of the run, and nothing keeps it. A change that is reverted a day after it merged, a bug ticket that names it, a fix a person makes to it, each says the run was worse than its verdict. A comparison of outcomes between configurations (a model, a skill, a lens set) has to count them against the run that made the change.

## Decision

### What is kept

One row for each, in `later_fixes`: the repository, the kind (`revert`, `follow_up_ticket` or `person_fix`), what it is (`ref`: a commit's sha, or a ticket's number), the pull request it concerns, the run that delivered that pull request, when it happened and when it was found. A kind and a `ref` in a repository is kept once, so a pass that reads the same commit again changes nothing. `ControlPlane.LaterFixes.counts_for/1` answers, for a list of runs, how many of each kind came after each, with zeros for a run that has none.

### Which run delivered a change

The run that opened the pull request: the first run of the ticket whose record has the pull request's address, and not a revision of it. The numbers a later commit or ticket may name are that pull request's number and its ticket's number. A change that no run of Hephaestium opened is not delivered by one and nothing is kept for it.

### Where it is looked for

For each repository in `HEPH_COMPLETENESS`, once an hour, whether or not webhooks are on, because a commit has no delivery that wakes it. The default branch's commits of the last 45 days are read through the code host boundary, and the tickets labelled `bug` made in the same days through the tracker boundary. What was kept before is not kept again, so an hour that was missed is made up for by the next.

### The rules

A **revert** is a commit whose subject is `Revert "<subject of the change>"` where that subject ends with `(#N)`, or whose message says `This reverts commit <sha>` of a commit that is among those read and whose subject ends with `(#N)`, where N is a pull request a run delivered. It counts whoever made it. A revert of a revert (`Revert "Revert "..."`) puts a change back and is not counted.

A **person's fix** is a commit by an account that is not an automation (type `Bot`, or a login ending `[bot]`) whose message names a delivered change as `fixes #N`, `closes #N`, `resolves #N`, `follow-up to #N` (or `of`, `for`), `regression from #N` or as `(#N)` other than the one that ends the subject, where N is a delivered pull request's number or its ticket's number. It counts only when it is made after the change merged and within 14 days of it: the merge is the commit on the default branch whose subject ends with the pull request's number. A commit whose subject ends with the number of a pull request a run delivered is that run's own work and is never a person's fix. The first number the message names that qualifies is the change it is linked to.

A **follow-up bug ticket** is a ticket labelled `bug`, made after the change merged where the merge is known, whose title or body names a delivered pull request or ticket as `#N`. It is linked to the first one it names.

### What it cannot see

- A fix that does not say which change it fixes. A commit that says "fix the parser" and names nothing is not found, so the counts are a floor.
- A bug ticket that does not name the change or its ticket, or that is not labelled `bug`.
- A revert whose message does not name the change (no number in the quoted subject, and a sha of a commit older than the 45 days read, or one not on the default branch's list).
- A person's fix made as a pull request opened under the same account that a run's pull requests are opened under, when its subject ends with a number a run did not open: it is a person's fix, which is right, but a fix the agent made under that account is told from it only by the pull request being one a run opened.
- A change that was not merged through a squash that puts the pull request's number at the end of the subject: its merge time is not known, so no fix of it is counted as inside the window and a ticket about it is accepted without the check that it came later.
- A bug that is the fault of a later change and not of this one, which names this one only because someone looked there first. The link says what the text says, not what the cause was.
- A change whose later fixes happen beyond 45 days of reading, or beyond the 14 days of the window for a person's fix.

### What this does not decide

How the counts are compared across configurations, and how they are weighed against the cost of a run; that is for the comparison, which reads `counts_for/1`.
