# 0089. A ticket whose pull request changes nothing against a base that gained commits is met by another change, and is not failed

## Status

Accepted

## Context

A ticket's goal can land through a pull request that is not its own. A dependency bump asked for in one ticket was merged first by a sibling ticket's pull request, so the first ticket's change was already on the base. Its run ended with a red pull request (the base was red for the same checks), was revised twice and was counted `heph:failed`, though its goal was met on the base. Two things were wrong: the ticket was reported as a failure, and the outcome figures counted it as one.

The control plane has two ways to learn that a goal is met. The agent can find the ticket already fixed and say so, which ends the run in a draft pull request that names the commit (ADR 0031); that happens inside a run, and a sibling's merge can come after it. The goal judge reads the ticket against the base after a merge. Neither reads a pull request that is still open when a sibling lands.

## Decision

- **Landed is read from the pull request, not guessed.** When settle looks at an open pull request on a branch the runtime made, and the pull request changes nothing against its base (the host lists no changed file), and the base has gained commits since the ticket's first run began, the change the pull request carried is on the base. Anything else leaves the pull request to be settled as it was: a diff that is not empty, one that cannot be read, a branch that is not the runtime's, and a base that gained nothing. No second judge is built, and a pull request that merely overlaps the base is never read as landed.
- **A failing pull request the base has covered is brought up to date first.** A pull request that is behind its base is brought up to date, with no revision counted, when every file it changes is a file the base has changed since, even where it failed a required check and would not otherwise be updated. With the base in, a change that is wholly on the base shows as an empty diff, which is how the case above is seen. Where the base still differs, the pull request is revised as before.
- **The ticket ends as already done.** Its own pull request is closed with a comment that says it changes nothing against the base and names the pull requests and commits the base gained (up to five, newest first; a subject ending `(#N)` names pull request N). The run keeps those commits. The ticket gets `heph:done` and a comment that says it is not a failure.
- **Whether the goal is truly met is the goal judge's.** The ticket is left for the completeness judgement as a merged one is, on the repositories that opted in, with the trigger `landed_elsewhere`. Nothing here closes the ticket.
- **The outcome figures count it apart.** A ticket whose run kept a landing is `met_elsewhere` in the delivery figures: not delivered and not not-delivered, so it is out of the delivery rate, and not open.

## Consequences

- A sibling's merge no longer turns a ticket into a failure or spends revisions on a change the base already has.
- The commits named are those the base gained since the ticket began, which may include ones that did not carry the change; the comment says "one of". Naming the exact commit would need the pull request's files from before it was emptied, which the control plane does not keep.
- A pull request that changes nothing for another reason, with the base having moved, would be closed and its ticket marked done; a person can reopen it, and the goal judge reads the base afterwards.
- One additive migration: a column on the workloads, empty for every run before this.
- The trigger `landed_elsewhere` is a new kind in the completeness trigger, shown in the dashboard's words.
