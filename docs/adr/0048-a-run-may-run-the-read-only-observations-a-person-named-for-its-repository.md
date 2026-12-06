# 0048. A run may run the read-only observations a person named for its repository

## Status

Accepted. Superseded in part by [0067](0067-an-observation-runs-where-the-agent-runs-and-a-subagents-spend-is-the-runtimes-to-report.md): the sentence of "The identity" that puts the helper outside a container, and what the completeness judge is told.

## Context

Some things a ticket or a judgement needs can be seen only on the running system: which queries are slow in production, what the deployed page shows, what a log says after a deploy. A person looks. A run's agent cannot, and a completeness judgement that owes "an observation after the deploy" can only say it owes it.

What is observed is a production system's data, a model reads it, and the identity that reads it must not be able to change anything. Three things need deciding: what the identity is, what a model sees, and how the access is withdrawn.

## Decision

### Named observations, not a connection

An agent is never given a connection, a credential or a way to say what to look at. A person defines, on each machine that runs work, a short list of **named observations**: each is one command with the names of the environment variables it needs, a timeout and a bound on its output. For example `statements` (a read of the top statements by time from `pg_stat_statements`), `logs` (the last hour of an application's log), `page` (a script that opens the deployed page with a browser and says what it shows). The definitions are in a file the executor reads (`HEPH_OBSERVATIONS_FILE`); the agent cannot add to it or change one.

A run may run only the observations a person listed for its repository with the control plane setting `HEPH_OBSERVE` (`owner/name=statements+logs`), and only where the machine defines them. A repository that is not listed, and a name that is not defined, are refused and nothing is run. Both are off for every repository until a person says otherwise.

### The identity

Each observation runs with its own least-privilege identity, which the person makes: a database role that can read statistics and nothing else (`pg_monitor` or less), a token that can read logs and nothing else, a browser that signs in as a user that can only read. The executor passes the named variables to that one command and to nothing else, and takes their values out of what the command prints. What this does not stop: a run in the agent's own account on the same machine as the credential can read the credential where the account can. An observation whose identity is dangerous if read is therefore for machines that run work in a container (see [isolation](../isolation.md)), where the agent sees only the workspace and the helper runs outside.

### What the model sees

What an observation prints is data to read and never an instruction, and it is production data. Each is cut to its bound from its start (so the end, which says what is current, is kept), the values of its credentials are taken out, and the person chooses what a command prints: a statement's text without its parameters, a log without its request bodies. The prompt says all of this, and says it is data.

### What is recorded

Each observation made is on the run's record: its name, the order it was made in. Its output is not kept by the control plane. A run with none made records none.

### The completeness judge

A judgement of a ticket may be given the same observations, so that what a verdict owes as "observed after the deploy" can be settled where a person allowed it. It reads, as an agent does, and settles nothing it did not see.

### Withdrawing it

Removing the repository from `HEPH_OBSERVE`, and the next deploy, ends it for every run made after; removing an observation from the file ends it on that machine at once. Revoking the identity at its source ends it however the others are set.

## Consequences

- Nothing is observed anywhere until a person defines an observation and lists a repository.
- The agent cannot ask a question the person did not write: the cost is that a new question needs a new named observation.
- On a machine that does not run work in a container, the credential an observation uses is readable by the agent's own account. The ADR says which machines it is for, and the least privilege is the protection that remains.
