# 0083. A pull request handed to a person at settle needs them, and is answered on the dashboard

## Status

Accepted

## Context

[ADR 0073](0073-a-failure-the-change-did-not-cause-is-handed-to-a-person-and-not-revised.md) hands a pull request to a person, instead of revising it, when a revision could not mend what is wrong. Settle ended such a workload settled, wrote a comment and the blocked label, and wrote no question. Three things followed on the first real hand-over:

- The board and the ticket page read a settled ticket that asks nothing as shipped, so a pull request waiting on a decision was shown as done.
- The answer form reads agent questions, so there was nothing to answer on.
- The comment said a person confirms the explanation or says it is wrong and the checks are revised, and no step of the kind existed. Only approving the ticket again moved it.

## Decision

- **What was handed over is kept on the workload**: the checks, the text that says why, and later the answer. Settle writes it when it hands a pull request over, also when the same head was announced before, and clears it when it settles the workload on anything else.
- **The ticket needs them.** `needs` has a kind of its own, `hand_over`, carrying the text, the checks and the answer once there is one. It holds while the ticket's newest run of its own is settled with something handed over and its pull request has not merged or closed, so such a ticket is never read as shipped, and the board puts it under "needs you".
- **A person answers on the ticket's page.** The answer goes to the route that takes an answer to a question, with the same session, the same CSRF token and the same rule that the person may write to the repository; the body says which it is. Nothing is sent to the repository as the person, and a ticket that was not handed over, or whose pull request has ended, or that has a later run, is refused.
  - `confirm`: the explanation is right. The ticket stays for the person to act on, as it did.
  - `wrong`, with a reason: the workload is made awaiting settlement again, the ticket goes back to being worked on (the running label in place of the blocked one), and the next pass does not hand the same checks over a second time: a check that ended at its time limit, a check that is red on the base, and a check whose log blames the machine are revised as any failing check is, and the person's reason is the first thing the run is told about each of them. The revision budget is the ticket's own.
  - The answer is kept with who gave it and when, and said on the ticket.
- **The comment names the way to answer**: the dashboard, what each answer does, and that approving the ticket again also resumes it.
- **Approving the ticket again** still resumes it, as for any ticket whose pull request is open; the hand-over is then answered by that.

## Consequences

- A ticket handed over is counted as one that waits on a person in the open-ticket limit, as any ticket with a need is.
- `workloads` gains one nullable column.
- An answer says wrong once, to the checks that were handed over: a later hand-over on a new head is asked again.
