# 0087. A ticket that is waiting with nothing happening is stalled, and says what it waits for

## Status

Accepted

## Context

A ticket's running label is set when its work starts and stays until it is settled, so a ticket whose work is waiting looks as healthy as one being worked. Two things followed from it:

- A ticket labelled ready showed the running label for hours with no workload claimed and no event, and nothing said that nothing was happening.
- A worker under its free-disk floor takes no claim and said so only in its own log. A ticket waiting for it sat unclaimed with no signal, and the dashboard could not tell it from a worker that was gone. The worker already tells the control plane when it starts and stops refusing, and the control plane kept that on the worker's token and used it for one alert, but no page showed it.

## Decision

- **Stalled is read from stored data, never from the label.** A ticket is stalled when it asks nothing of a person, is not settled, its pull request has not merged or closed, its next step is waiting, and nothing has happened to it for a stated time. "Nothing has happened" is the latest of: an event of any of its workloads, a workload made, started, claimed, finished, reported or settled, its pull request changing, and the moment its work began to wait. The time is `HEPH_STALLED_MINUTES`, an hour unless set. A ticket that needs a person (a question, a failed run, a hand-over, a verdict) is waiting on them and is not stalled.
- **It says what it waits for, where the control plane can tell.** In this order for work waiting for a worker: no worker of the approver has been in touch lately (a claim matches a worker's login to the workload's approver); every worker of the approver that is in touch is refusing for disk, with the free space and the floor it gave ("no worker is claiming: free disk is 4.1 GB, the floor is 5 GB"); something holds the queued work back, as the board already says; or workers are there and none has claimed it. For work that has ended well and is waiting on its pull request: a check that has not finished, or a pull request not yet opened. A worker that refused and then went quiet counts as refusing, not as gone.
- **It is shown the same way everywhere.** The board has a group of its own for stalled tickets, between "Needs you" and "In flight"; a ticket's page has a panel above the rest; both carry the kind, the words and since when.
- **A worker's disk is shown on the workers page.** Refusing, with the free space and the floor and since when; claiming again, with when the refusal began and ended; or the figures when it never refused. The refusal clears when the worker says so, and the clearing is kept (two additive columns on the token) so it is shown the same way.
- **The finding is told once on the ticket.** A pass that finds a stalled ticket writes one comment, keyed by the ticket and the time it last moved; later passes find the note made and write nothing. When the ticket moves, one more comment says so. A comment that could not be written is taken back and tried again by the next pass.

## Consequences

- Three additive migrations: two nullable columns on the device tokens, a table of the notes made, and three nullable columns for the last clean-up.
- A new recurring job, every ten minutes, reads only stored data and writes only the ticket comment.
- The control plane cannot tell a ticket waiting for an approval from any other waiting, because an approval is the label and the label is not read; such a ticket is stalled as waiting for a worker, which is where its approved work is.
- The worker's own clean-up of finished runs ("removed N workspaces, freed X") is reported after each clean-up that removed something, and after one that removed nothing while the worker is under its floor (`POST /worker/cleanup`, a body of the number removed and the bytes freed). The control plane keeps only the last, with when, as three more nullable columns on the device token, and the workers page shows it; a worker of an older release says nothing and is shown as having reported no cleanup, and a worker of a newer release talking to an older control plane has its report refused and ignored. A worker that is refusing claims, and whose last clean-up after the refusal began freed nothing, is shown with what is known and no more: the space is not in the workspaces of finished runs that it may remove.
