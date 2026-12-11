# 0078. A run's agent session is recorded, and kept for as long as its workspace is

## Status

Accepted

## Context

A person should be able to start in a chat, see what a blocked run asked, and later drop into a session of that run. Everything built for that needs two things the run did not give: which agent session the run was, and the session itself. The executor started Claude Code with `--no-session-persistence`, so no transcript was written, and the run's record said the runtime it asked for but not the session the runtime reported.

A run's directory already has a clean-up rule. A run that completed deletes its checkout as it ends. A run that ended any other way keeps it for a window, one hour unless `--keep-hours` or `HEPH_WORKSPACE_KEEP_HOURS` (under `heph run`) or `--keep-runs-hours` or `HEPH_WORKER_KEEP_RUNS_HOURS` (on a worker) says otherwise, and drops its build output at once. The agent's configuration directory is `work/<workload id>.claude-config`, inside `work/`, so the rule already reaches it.

## Decision

- The record names the agent session: the runtime, the session id the runtime reported, and the name of the container the agent's commands ran in where there was one. A runtime that reports no id leaves it empty, which is read as "not recorded" and is never made up. A run that started no agent has none. Where more than one agent started, the record names the last that worked, not a reader of the run's own change, since that is the one a person would ask about. The record's field is optional, so a record kept before it is read as before.
- The agent is no longer started with `--no-session-persistence`, so its session is written to the run's configuration directory. A call that only answers a question still is started with it, so such calls leave nothing in the store.
- The session store is kept for as long as the run's workspace is, and removed with it. No setting of its own is added: the window is the workspace's. The discard of build output does not enter it. After each clean-up the worker and `heph run` warn when the store is gone while the workspace stays or stays when the workspace is gone.
- The record, with the session id, outlives the transcript. A session whose store has been removed can be named and cannot be read.

## Consequences

- The transcript is the runtime's own, written by it and not passed through the executor's redaction of events and records, so it can hold what the agent saw, secrets included. It stays on the machine that ran the run, in the run's directory, for the window and no longer; it is not uploaded and the control plane stores only the id and the names.
- A failed run's disk use rises by the size of its transcripts for the window. Build output, which is most of a workspace, is still dropped at once.
- A container is removed when its command ends, so its name finds the run in the host's logs, not a container to enter. Dropping into a run later starts a new container with the same limits.
- Cortex Code is recorded the same way once its adapter reports a session; until then its runs say "not recorded".
