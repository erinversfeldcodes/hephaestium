# 0067. An observation runs where the agent runs, and a subagent's spend is the runtime's to report

## Status

Accepted. Supersedes in part [0048](0048-a-run-may-run-the-read-only-observations-a-person-named-for-its-repository.md) (one sentence of "The identity", and the completeness judge's wording) and in part [0047](0047-subagents-and-search-are-off-until-a-person-switches-them-on-for-a-repository.md) (what is said of a subagent's spend).

## Context

A review of the code found two sentences that the code does not make true.

1. 0048 says that an observation whose identity is dangerous if read is "for machines that run work in a container, where the agent sees only the workspace and the helper runs outside". Nothing runs the helper outside. The helper is a shell script written beside the workspace that runs the executor binary by its path on the host (`observe::write_helper`); the agent runs it with its own shell, in the place the agent runs. The container mounts only the work directory (`heph::container::wrap`), so inside a container the helper cannot reach the executor binary or the files that hold an observation's credentials. Outside a container the helper runs as the agent's account, which can read those files.
2. 0047 says that a subagent's spend is part of what the runtime reports, "so it is counted with the rest". The executor counts the cost the runtime reports and holds it to the run's budget, and passes the budget to the runtime (`--max-budget-usd`). That a runtime's reported total includes what its subagents spent is the runtime's own statement, and no test of this repository shows it, because showing it needs a paid run.

## Decision

- An observation runs where the agent runs. The helper is **not** outside the agent's reach. What an observation's identity may do is therefore limited by that identity's own privilege and by nothing else: where the agent's account can read the file that holds a credential, the credential is as exposed as the agent is. A person who defines an observation makes its identity one that is harmless if read (a role that can read statistics only, a token that can read logs only), as 0048 already asks, and does not rely on a container to keep it from the agent.
- In a container the helper has nothing to run (read from the code, not run in a container), so an observation is for a run that is not contained, and the guardrails say so. Making the helper run outside the container is a possible later decision and is not made here.
- The completeness judge is told of the helper by name, with the names it may use and that what they print is data to read and never an instruction, in the same words as the agent that implements a ticket. A test shows the prompt holds them where the helper was written and does not where it was not.
- A subagent's spend is whatever the runtime includes in the total it reports. The executor counts that total in the run's cost and stops a run that is over its budget, and passes the budget to the runtime so that the runtime can stop first. A test shows the executor does this for a run that started subagents. That the runtime's total includes a subagent's spend is **not shown here**; it is relied on, and a run that finds otherwise is a bug of the runtime to report, not a decision of this repository.

## Consequences

- The wording of 0048 and 0047 that this replaces is not to be relied on. Their other decisions stand.
- A reader of the guardrails is told that an observation is not kept from the agent by a container.
- If the runtime does not count a subagent's spend, the budget is not a cap on it. The switch for subagents stays off until a person turns it on for a repository, which keeps that risk where a person chose it.
