# 0080. A person drops into a run that is not live, in a container with the run's own limits and no token that pushes

## Status

Accepted

## Context

When a run is blocked or has ended, the person who has to decide should be able to talk to the agent that did the work, with what it saw. [ADR 0078](0078-a-runs-agent-session-is-recorded-and-kept-for-as-long-as-its-workspace-is.md) made the session reachable: the record names the runtime and the session id, and the runtime's store is kept with the workspace. What was missing is a way in that is no weaker than the run: a session on the host, with the person's own shell, files and network, would be a hole the agent never had.

## Decision

- `heph attach RUN` starts a container of the run's own image, with the flags of the run's commands (it is built by the same function, with a terminal added): the run's user, no capabilities, no new privileges, the capped executable `/tmp`, the limited network and the proxy. The run's work directory is mounted at the same path, as for the agent, the working directory is the workspace, and the runtime's own resume is run in it: `claude --resume <session id>`, with the run's settings file and `--setting-sources user`. The settings file is the one the executor wrote for the agent, so the command check and the deny list are the agent's. The container is named for the run and removed when the person leaves.
- It runs on the machine that holds the run, reads the run's directory, and opens no port.
- The executor writes the container the run used (image, network, proxy, whether the network was said to be open) to `container.json` beside the record. Attach reads it and never guesses: a run with none is refused.
- It refuses, and says which: a live run (its lock is held, or a process works under it, as a worker's sweep reckons it), a run with no record, a record naming no session, a runtime that is not Claude Code, a workspace that was removed, a session store that is missing, settings with no command check, no recorded container, a recorded network that was not limited and not said to be open. Before the container starts, the line is checked once more for the cap drop, no new privileges, the user, removal and the limited network.
- While the person is in, attach holds the run's lock, so a worker's sweep does not take the workspace and a second attach is refused as live.
- The session has the one credential the agent had for the model, passed by name, and never the token that pushes. A push the person makes is made by the agent's runtime, in the container, through the command check and the same settings, with no credential to push with.
- What the person did is appended to `interactive-sessions.jsonl` in the run's directory: a `started` line and an `ended` line, with the operating system's user, the GitHub login where given (`--github-login`), the times, the seconds, the exit, and `turnsBy: person`.

## Consequences

- A person's session has the same limits as the agent's, and no more. It can still do what the agent could: read the workspace and the session, run what the check allows, reach what the proxy allows.
- The transcript is the runtime's own, written by it into the store, and it can hold what the agent saw, secrets included. It stays on the worker, with the workspace, for the window, and a person's turns are written into it too.
- The record is on the worker only. The control plane does not yet see an interactive session, so a run a person took part in is not yet counted as an intervention in the soak and outcome figures. That needs a field in the run record, the worker reporting the file, and the figures reading it; it is left for a ticket of its own.
- A run that ran before the executor wrote `container.json` cannot be attached to.
- Cortex Code is refused until its adapter reports a session and its resume is known.
- The command check installed in the settings file is read, not regenerated: the agent could have written the settings file, which is in the one directory it can write. A session that starts from a changed file has the check the agent left. Regenerating it needs the executor's own settings and is left open.
