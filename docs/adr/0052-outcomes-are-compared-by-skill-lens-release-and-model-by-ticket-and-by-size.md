# 0052. Outcomes are compared by skill, lens, release and model, by ticket and by size

## Status

Accepted.

## Context

The question is which skills, lenses, releases and models work. The control plane keeps most of what it takes to answer it: a workload's request and record, the pull requests, the spend ledger, the reviews and the judgements of whether a ticket's goal is met. It did not keep how big a change is, and without that a model that is given small tickets looks better than one given large ones (#492). A number is also easy to read as more than it is: a mean over the tickets that are known, with the unknown ones left out of sight, says nothing about them.

## Decision

**The unit is a ticket.** A ticket is its runs together. It is in a report's window when its first run was made in it. A ticket is counted under every skill, lens or model it had, so a grouping's sample sizes can add up to more than the tickets, and the report says how many tickets there are. A ticket with none recorded is under `unknown`; it is never put under a guess, and what a run's record does not say is not filled in from what is configured today.

**What puts a ticket in a group.**

- *Skill*: the skills the ticket's runs that make or fix the change (implementations and revisions) loaded, from their records.
- *Lens*: the lenses that gave a verdict on the ticket's pull request, from the reviews' records. A ticket no review gave a verdict on is `unknown`.
- *Release*: the Athenaeum tag the ticket's first implementation ran under, from its record. A ticket has one release, so the groups are tickets that do not overlap.
- *Model*: the models that answered the ticket's implementations and revisions, from their records (what was asked for is not what answered).

**What each measure means.** Each says how many tickets it is known for and how many it is not, and its mean and median over those it is known for.

- *Delivery*: delivered is a ticket whose pull request merged. Not delivered is one whose pull request was closed without merging, or that opened none and whose newest run that makes the change ended failed, timed out or cancelled with nothing left to run. Anything else is open and is counted apart, for or against nothing. The rate is delivered over delivered plus not delivered, and is absent when none is decided.
- *Review rounds*: the reviews a lens made of the ticket's pull request before it approved, where a round is one review that gave a verdict. For a row of one lens it is that lens's rounds; for any other grouping it is the most rounds any one lens made. A ticket no review gave a verdict on is unknown, not zero.
- *Rework*: the revisions the ticket's pull request needed. Known for every ticket.
- *Cost*: dollars in the spend ledger for the ticket, over every step, reviews and judgements included. A ticket whose runs reported only tokens is unknown, because dollars and tokens are never added or converted.
- *Time*: hours from the ticket's first run being made to its pull request merging. Known only for a delivered ticket.
- *Verdict after the merge*: of the delivered tickets, what the newest judgement made once the pull request had merged said: met, not met, owed or something else. A merged ticket not judged since is counted as unjudged and is not in the rate. A judgement made before the merge is the evidence the merge was made on, and does not count.

**Size is recorded and compared.** The executor reads how big a change is from the commit it delivers, as `git diff --numstat` against the commit the run started from, and puts the files changed and the lines added and deleted in the pull request event, which the run record keeps. Only a run that opens the pull request says them, because a revision's would be what it added to a branch that already had the change. A ticket's change size is that of the first run that opened a pull request. A run with none recorded, because it was written before they existed or a size could not be read, is `unknown`; it is never estimated. A change is *small* below 100 lines (added plus deleted), *medium* from 100 to 499 and *large* from 500. A ticket is sized by the characters of its body as it was approved: *small* below 1,000, *medium* from 1,000 to 3,999 and *large* from 4,000, and *epic* whatever its length when the tracker records sub-issues under it. A report can be asked for one change size or one ticket size, and every row says how many of its tickets are in each band, so that the likeness of what is compared is seen and not assumed.

**Later fixes.** What was fixed after a merge is measured by another record. The report has a column for it, empty and marked as not measured, so that it is added to the comparison and not made again.

## Consequences

- A comparison of two models, skills, lenses or releases is only as good as the likeness of the tickets given to each. The report shows the sizes beside the numbers and can be narrowed to one band; it does not correct for them.
- Runs from before the size was recorded are unknown for size and stay so. The comparison by size fills as new runs are made.
- A grouping that counts a ticket under each skill or model it had cannot tell which of two used together did the work. It says how tickets that had it fared, not what it caused.
- Thresholds are in one place in the control plane and are returned by the report, so the dashboard states what the bands are from the same source.
