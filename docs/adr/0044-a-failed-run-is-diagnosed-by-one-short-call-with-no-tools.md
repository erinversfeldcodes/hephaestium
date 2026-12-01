# 0044. A failed run is diagnosed by one short call with no tools

## Status

Accepted

## Context

A failed or timed-out run says the step it was in and what the agent last said. Working out what stopped it took a person reading its events, and the causes proposed without that were guesses. The same fault in the system that runs the work could stop many tickets before anyone connected them.

## Decision

- **A run that fails or times out ends with one more call of its runtime**, given why it ended, where its time went and what the agent last said. It is allowed no tool, two minutes and $0.25. Its answer is a short name for the cause, a sentence for a person and whether the cause is in the system or in the ticket.
- **The control plane asks for it per workload**, and gives the names of causes seen lately so that one cause keeps one name. `HEPH_DIAGNOSE=off` turns it off. A run started by hand is not diagnosed.
- **Its words are not events of the run**, so the agent's own account stays the last thing the run says. Its cost is a step of the record.
- **A cause in the system that stops three different tickets in seven days is proposed once as a ticket**, which is not approved: a person decides.

## Consequences

- Each failed run costs a little more and ends a little later.
- A diagnosis is a model's reading of a summary. It is shown and passed on as a finding and never acted on by itself.
- Counting repeats depends on the model reusing a name; two names for one cause delay the proposal.
- Where a dashboard address is set, the words are read there and not on the code host.
