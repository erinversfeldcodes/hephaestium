# 0077. An agent proposes tickets and the runtime files them, and an agent can end a run blocked

## Status

Accepted

## Context

The skill an agent follows when it finds a gap outside its change says to open a follow-up ticket. No agent can: the worker image has no `gh`, no token that writes issues reaches the agent, and the agent's only outputs are fixed files. The skill's advice was therefore either ignored or satisfied by writing the gap in prose that nobody filed.

Two soak tickets met the same red base and were handled in opposite ways, and the agent's choice, not a rule, decided which. A revision whose failing checks the change did not cause, and cannot mend within the ticket, had two exits: change something it should not, or end having changed nothing, which the runtime read as a failed revision and spent more revisions on ([ADR 0073](0073-a-failure-the-change-did-not-cause-is-handed-to-a-person-and-not-revised.md) already hands such a failure to a person when the runtime can see it is not the change's; this is the same hand-over when the agent is the one who can see it).

## Decision

- **An agent may propose; it never creates.** An agent may leave `.heph-followups` in its workspace: a JSON array of at most five entries, each with a title, how to reproduce the problem, the cause if it knows it, and a proposed fix. It may leave a request for a label in an entry, which has no effect. It may not create, label, comment on, close or edit any ticket, and it is told it may not.
- **The executor reads and bounds the file; it does not act on it.** The file is read once the run has an outcome of its own (completed, blocked, or pushed without a pull request). Entries beyond five, an entry without a title or a way to reproduce it, and every field over its bound are dropped, text that looks like a secret is taken out, and a file that cannot be read is ignored. Each of these is a note in the run's record. None is a failure of the run. The result carries the entries in a new optional field of the run record, which a reader that does not know it ignores.
- **The control plane files each entry, with its own credential.** Each becomes an issue with no label at all: never `heph:ready` and never any `heph:*` label. An entry that asks for a label is filed without it, and the ticket's comment says so. The body says which run of which ticket proposed it, that nobody has approved it, and quotes what the agent wrote as data to check. A title is filed once for a ticket, whatever its case or spacing; at most five are filed for a run, which the control plane checks again whatever the executor said. The filed issues are named in a comment on the ticket and on the ticket's page of the board. An issue that could not be filed is said so and is tried again when a run proposes it again.
- **A resolution of `blocked` ends the run blocked.** `.heph-resolution` may say `blocked`, with a reason after a colon. The executor ends the run blocked, with the reason in the question, and pushes nothing, as it does for a question the agent wrote. The ticket then ends `heph:blocked` with the reason quoted as data and a person is asked; no further revision is made. A question file the agent also wrote is asked in its place. A diff the agent left is not pushed: an agent that says the change cannot go on is not also delivering it. `complete`, `partial` and `resolved-by` mean what they meant.
- **A blocked run is not a failure.** It is in no count of failed runs, and is left out of the delivery and wasted-time figures, as any run that ended on a question is.

## Why the runtime creates the issues and the agent does not

- **The agent's text is not a decision.** An agent that could write issues could write `heph:ready` and start work no person approved; approval of a ticket is a person's, and everything that costs money starts from it. A runtime that files the entry unlabelled keeps that line where it is, in one place that can be tested, instead of in the agent's restraint.
- **A credential that can write issues should not be in a container that runs a model's commands.** The agent's container reads the repository and has a limited network by design. Giving it a write token for a proposal would widen what a prompt injection in a log or a ticket can do from a changed file to a public issue.
- **The runtime can bound and deduplicate what an agent cannot.** Five entries, one issue per title for a ticket, a retry that makes none twice: these need the control plane's memory of what it already filed.
- **The cost is that the agent cannot say what it filed.** It does not know the number of the issue it proposed, so it cannot link to it from its description. The ticket's comment and the board name it instead.

## Consequences

- A person decided on 2026-12-12 that the agent's words may stand as the first draft of the issue, and that a person (or an agent a person prompts) reviews and edits it before it is approved with `heph:ready`; the body says so. The issue body holds the agent's words, as the proposal must, so they are public once filed. They are fenced as data, secrets and secret-shaped text are taken out before the record is kept, and the body says they are a proposal and not a fact. A repository where that is not acceptable does not get its proposals filed until the body can point behind the login instead; this is the same trade as for an agent's account on a ticket, decided the other way because the issue has nothing else to say.
- A run that proposes nothing, and one that ends `complete` or `partial`, behave as before.
- An agent that writes `blocked` where it could have fixed the gap has stopped a ticket it could have finished. The cost is a person's attention, and the reason it gave is what they read; whether agents over-use it is something the board's blocked count shows and a later change can answer.
