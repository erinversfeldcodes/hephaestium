# What an agent is given and what is recorded of its context

This is a description of what the code did when ADR 0058 was decided, moved out of that record because
a description is not a decision and goes stale when the code changes. The decision is in
[ADR 0058](adr/0058-context-is-given-up-front-only-for-what-the-run-cannot-find-and-its-size-compactions-and-cache-use-are-recorded.md);
where this page and the code disagree, the code is right and this page is to be corrected. The
"before this decision" sentences below say how things stood on the day it was written.

Read from `crates/executor/src/claude_code.rs`, `attempts.rs` and `earlier_attempts.ex`; none of it is changed by this decision.

- The agent starts with `claude -p --output-format stream-json --verbose`, its prompt on standard input. A revision, a retry and a question answered by a person are each a new agent with a new prompt and a new session. The session of each is kept in the run's configuration directory beside the workspace, for as long as the workspace is kept (see the README), and the run's record names the session of the agent that did the work. Before this was recorded the agent was started with `--no-session-persistence`, and nothing of its session survived the run; a call that only answers a question still is.
- The prompt holds the ticket's number, title and body; the answers a person already gave (fenced, as data); how each of the latest three earlier attempts ended and why (fenced, as data, bounded to 8,000 bytes together); the reach section when subagents or search are on; what the revision or the unpushed change needs; the instructions for the question, resolution, commit message and description files; and the sections the repository's manifest gives (migrations, tools, testing, time, load).
- Beside the workspace and not in it is a read-only folder of this ticket's earlier attempts, one folder each, newest first, with gate output, blocking findings, the checks the attempt was made to fix and where its time went, each file bounded. The prompt names the folder and says to read it when it helps. It is the only place a second attempt can read what the first one found.
- Skills are installed in the runtime's own configuration and the agent loads one when it asks for it; the repository's documents are in the workspace and are read when needed. Neither is pasted into the prompt.
- The stream is read for `assistant`, `user` and `result` lines. Before this decision only the `result` line's usage was read, and it is a total for the whole run.
- The one recorded run in the repository (`crates/executor/tests/fixtures/claude-code/read-file.jsonl`) has no usage on its assistant lines, only on its result, so the per-request figures are unknown for it. The assistant-line usage the executor now reads is the runtime's message object with the same four counts as the result's, and the fixture that tests it (`long-run.jsonl`) is written by hand in that shape, not recorded from a live run.
- Before this decision nothing in the executor or the control plane mentioned compaction. The runtime compacts a conversation by itself when it grows; the executor neither asks for it nor limits it.
