# What the outcomes report counts now

This adds to the record of how outcomes are compared, and changes none of what was decided there.

## Later fixes are in the comparison

Each row carries what came after the merged tickets in it: how many tickets the figure is known
for and how many it is not, and, over the known, the reverts, the bug tickets that name the
change and the fixes a person made, and how many tickets had at least one.

A ticket is known only if its repository is read for later fixes (the repositories whose merged
tickets are judged) and its pull request merged, since nothing can have come after a change that
did not land. Every other ticket is unknown, never zero, so a repository nobody reads does not
look like one with no reverts. The report's own `later_fixes` says whether any repository is read
and for how many days after a merge a person's commit still counts as a fix of it.

## Review rounds

A round is a review of a lens that gave a verdict, counted up to and with the one that approved.
A review of the same lens after that is of a pull request that changed since, and is not a round
of it. A lens that never approved has every round it made.

## Median

Every measure is served with its mean and its median over the tickets it is known for, in the
API and in each row. The median is what to read where one ticket was far out.
