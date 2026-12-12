# 0086. A run measures, then changes its approach or ends blocked, when the evidence contradicts its ticket

## Status

Accepted

## Context

On gazebolang #104 (pull request #106) the ticket named a cause as "a candidate cause, not measured" and asked for bounds. Runs added bounds without measuring and were blocked twice by the lenses for it. A third run pushed back correctly and ended blocked with the exact error. After the owner changed the aim, a revision chose bounds carried over from earlier attempts, found a 3 to 4 MB effect against about 300 MB it could not explain, and ended failed. It could not say that the cause was not in what it could change or measure.

[ADR 0077](0077-an-agent-proposes-tickets-and-the-runtime-files-them-and-an-agent-can-end-blocked.md) gave a run the means to say so (a resolution of `blocked`, and a follow-up file). [ADR 0084](0084-a-ticket-may-state-a-measurable-aim-and-settle-checks-the-pull-request-s-evidence-against-it.md) gave a revision the aim's figures. Nothing told a run that a ticket's description is not obeyed against the evidence, and nothing told a revision when to stop.

## Decision

- **The method is a skill, `pivot-or-push-back`, in Athenaeum.** It says to state the aim apart from the means, measure the figure and the part the ticket blames, choose to carry on, to change the approach to the same outcome, or to push back, say a changed approach in the description with the figures, and end blocked with the finding, why it stops the task and what would be needed. It says how to propose an investigation the container cannot do, through the follow-up file. A run records that it loaded it as it records any skill, so it can be measured as a skill arm.
- **A repository takes the skill as it takes any other**: it names `pivot-or-push-back` in the skills of its `.athenaeum/lock.toml` and syncs. The executor already installs the skills the lock names for the agent, and records them. Nothing new loads it.
- **The prompt says the part that holds without the skill.** Every implementation and revision prompt says that a ticket's description is not obeyed against the evidence, to measure first, to change the approach to the same outcome with the figures in the description or to write `blocked: ` with the finding and what would be needed, not to carry a bound over without a measurement, and to end blocked after two changes of approach without the figure moving. It names the skill. It adds no file and no outcome.
- **The aim finding counts the heads.** The finding a revision carries when the aim did not move (ADR 0084) says, from the first head, to measure and change approach or end blocked with the figures. Counting the heads of the pull request's chain on which the figure did not move, a revision made after two changes of approach (the third such head) is told to make no further change of the same kind and to end blocked with the figures before and after for each head. This is an instruction and not a stop: settle's verdict, and the number of revisions it makes, are as they were.
- **A follow-up is how a run proposes the investigation it could not do.** This is the channel of ADR 0077, unchanged: the run proposes, the control plane files it with no label, and a person reviews it before it starts.

## Not decided here

- Whether a run is measurably better for the skill. That needs a replay-corpus entry built on a false premise (a ticket stating a cause its stand-in evidence contradicts, with a pull request whose figure does not move). The corpora under `evals/` are frozen, so none is added here.
- A repository's lock is its own. This changes no repository's lock.

## Consequences

- A run that meets evidence against its ticket can end blocked with the figures. It is not a failure and is in no failed count (ADR 0077).
- The prompt grows by one paragraph on every implementation and revision.
- Two changes of approach is a number written down, and a ticket whose second change moved the figure but not enough counts as not having moved only if the check says so (ADR 0084's margin).
