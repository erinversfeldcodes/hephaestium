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

## A merge onto a red base is left out of the failure comparison

When a pull request is recorded as merged, the control plane reads the checks of the commit it
merged onto: the first parent of the merge commit, which for a merge, a squash and a rebase alike
is the default branch's tip just before the change landed. It keeps `green` when they all passed,
`red` when any failed, and `unknown` when it cannot say: the merge commit has no readable parent,
the commit has no checks or they still run, or a read failed. It is never green by default.

The change's own base commit (what the code host calls its base as of the change's last update)
is not used where a merge commit is known, because after a squash or rebase it can be an old
commit that main had already left. It is the fallback only where the code host names no merge
commit yet; a merge commit whose parent cannot be read is unknown and does not fall back to it.
A green or red reading is kept; an unknown one is read again the next time a delivery names the
pull request. A change that has not merged has none.

A ticket whose change merged onto a red base is left out of the comparison of what came after the
merge: its later fixes (reverts, bug tickets, a person's fixes) are not counted against it, and
neither is the verdict made after its merge. The failure may be the base's. The later fixes are
still kept; only the comparison leaves them out. A ticket with an unknown base stays in the
comparison and is counted and shown as unknown, so the comparison is no better than before for
it and says so.

Each row carries `base_checks` (`green`, `red`, `unknown`, and `left_out`, the number of its
tickets left out for a red base), its `later_fixes` carries `left_out`, and the report carries
`left_out_for_red_base`. The `runs` table of the export carries `base_checks` and
`left_out_for_base` for each run whose pull request merged.

## A pull request that ended before it was recorded

A branch's pull request is looked up in every state before a new one is made. If the answer to
opening it was lost and a person merged or closed it before the next pass, that pull request is
still the run's: it is recorded, a merged one counts as delivered and the run settles as done, and
a closed one that was not merged counts as not delivered and settles as abandoned, exactly as when
it is closed after being recorded. No second pull request is opened for a branch a person closed.
Where a branch has several, an open one is taken, else the one made most recently.

## Review rounds

A round is a review of a lens that gave a verdict, counted up to and with the one that approved.
A review of the same lens after that is of a pull request that changed since, and is not a round
of it. A lens that never approved has every round it made.

## Median

Every measure is served with its mean and its median over the tickets it is known for, in the
API and in each row. The median is what to read where one ticket was far out.
