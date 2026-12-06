# 0051. An epic is delivered per child or on an integration branch

## Status

Accepted. Supersedes in part [0021](0021-an-epic-is-an-integration-branch-with-a-pull-request-for-each-child.md), which made every epic an integration branch with a pull request for each child: that is now one of two ways, and per child is the default. The ticket that asked for this called the earlier decision "ADR 0042"; no file with that number was ever committed to `docs/adr`, and this is the first record of the choice.

## Context

Until now each child of an epic was delivered the same way as any ticket: its pull request goes to the default branch and merges there. Some repositories land an epic whole, on a branch of its own, because its parts are not fit to ship one at a time, and review and judgement of the whole is worth more than of the parts (#498).

## Decision

**Two ways.** *Per child* (the default) is unchanged. *On an integration branch* sends each child's pull request to `epic/<number>` and then one pull request carries that branch to the default branch.

**Who chooses.** A repository chooses with `HEPH_INTEGRATION`, a list of repositories. An epic overrides its repository with a label: `heph:integration` chooses the branch, `heph:per-child` chooses the default. An epic with neither label follows its repository. Nothing is on for any repository until a person lists it.

**The children.** When a child of an integrated epic is taken in, the control plane makes `epic/<number>` from the tip of the default branch if it is not there, and builds the child's workload from that branch (`heph workload --base-branch`, which only reads). The run's pull request is opened against it, its checks run on it, and it is reviewed and merged as any pull request is. A repository's workflows must run on pull requests to that branch for its checks to run; nothing here changes a repository's workflows.

**The whole.** Once every child has closed, the control plane makes one more workload for the epic's ticket, approved as the work beneath it was. It runs no agent: it ends with `epic/<number>` pushed, so the pull request from that branch to the default branch is opened, checked, reviewed under the lenses its changes need, and merged by what does so for every other. It is a workload like any other, so it shows on the ticket page, and a review that blocks it is revised like any other.

**Judging.** An epic delivered per child is judged when its children have closed. An integrated epic is judged only after the pull request has merged, because only then is what the children built where the judgement looks. If that pull request is closed without merging, a person decided, and nothing opens another by itself.

**Closing.** The pull request refers to the epic (`Refs #n`) where the epic is judged after merging, and closes it (`Closes #n`) where it is not, as for any ticket. A child's merge into the branch is not a merge into the default branch, so GitHub does not close the child by it; a child is closed by its judgement where closures are on, and by a person otherwise.

## Consequences

- A repository with no setting, and an epic with the `heph:per-child` label, are delivered exactly as before.
- A branch that cannot be made, or read, is a workload that could not be built, said, and tried again; it is never silently based on the default branch.
- An epic whose children close before an integration branch exists for it (it was chosen late) is not assembled twice: the first pull request is the epic's; a person can open another.
- A person who does not want a pull request of the whole reviewed by an agent turns reviews off for the repository, as for any pull request.
