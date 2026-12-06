# 0058. Context is given up front only for what the run cannot find, and its size, compactions and cache use are recorded

## Status

Accepted

## Context

A run lasts 30 to 60 minutes and its agent makes hundreds of model requests. Nothing states what the agent is given at the start, what is left for it to read, what survives from one attempt to the next, when a subagent may be used, or who shortens the conversation when it grows. The behaviour exists, spread over the executor's prompt, the attempts folder (`crates/executor/src/attempts.rs`), the earlier-attempt text the control plane builds (`ControlPlane.EarlierAttempts`), ADR 0047 and the runtime's own defaults, but no decision holds it together, and nothing is recorded that would show a change to any part of it helping or hurting. A change of policy decided without a measure is an opinion. The replay corpus and paired comparison (ticket 251) are being built separately and are how such a change is to be judged; this decision does not depend on them being finished.

## What the code does today

Read from `crates/executor/src/claude_code.rs`, `attempts.rs` and `earlier_attempts.ex`; none of it is changed by this decision.

- The agent starts with `claude -p --output-format stream-json --verbose --no-session-persistence`, its prompt on standard input. Nothing of the runtime's own session survives a run: a revision, a retry and a question answered by a person are each a new agent with a new prompt.
- The prompt holds the ticket's number, title and body; the answers a person already gave (fenced, as data); how each of the latest three earlier attempts ended and why (fenced, as data, bounded to 8,000 bytes together); the reach section when subagents or search are on; what the revision or the unpushed change needs; the instructions for the question, resolution, commit message and description files; and the sections the repository's manifest gives (migrations, tools, testing, time, load).
- Beside the workspace and not in it is a read-only folder of this ticket's earlier attempts, one folder each, newest first, with gate output, blocking findings, the checks the attempt was made to fix and where its time went, each file bounded. The prompt names the folder and says to read it when it helps. It is the only place a second attempt can read what the first one found.
- Skills are installed in the runtime's own configuration and the agent loads one when it asks for it; the repository's documents are in the workspace and are read when needed. Neither is pasted into the prompt.
- The stream is read for `assistant`, `user` and `result` lines. Before this decision only the `result` line's usage was read, and it is a total for the whole run.
- The one recorded run in the repository (`crates/executor/tests/fixtures/claude-code/read-file.jsonl`) has no usage on its assistant lines, only on its result, so the per-request figures are unknown for it. The assistant-line usage the executor now reads is the runtime's message object with the same four counts as the result's, and the fixture that tests it (`long-run.jsonl`) is written by hand in that shape, not recorded from a live run.
- Before this decision nothing in the executor or the control plane mentioned compaction. The runtime compacts a conversation by itself when it grows; the executor neither asks for it nor limits it.

## Decision

### What is given up front, and what is left to be read

An agent is given, in its prompt, what it cannot find for itself and what must not be missed: the ticket, the questions already answered, how earlier attempts ended in a few lines, what a revision or an unpushed change is blocked on, the reach it was allowed, and the rules about the files it must write. It is not given the text of a skill, of a manifest document, of a gate's output, of a lens's finding in full, or of an earlier attempt's detail. Those are on disk and the prompt says where. The rule is that a fact is in the prompt when the agent would act wrongly without it and cannot be expected to look for it, and is on disk when it helps only some runs, because every byte in the prompt is read by every request of a run and is paid for on each, even when served from the cache.

A change that moves a section from disk into the prompt, or the other way, is a change of policy and is compared as below.

### What persists between attempts

Only two things persist: the structured earlier-attempt detail (the text in the prompt and the folder beside the workspace, both built from stored run records and bounded) and the files of the workspace itself where an attempt's change was kept (`continue_from`). The runtime's conversation, the agent's reasoning and any summary of either do not persist, and nothing is kept in a memory file that the agent writes for its successor: a note an agent wrote about itself is an unchecked claim, where a recorded finding or gate output is a fact. A failed attempt therefore starts again from what was recorded about it, not from what it believed.

### Who shortens a conversation

The agent runtime does, and Hephaestium does not. Hephaestium writes no summary of a run's conversation, drops no part of it and does not call the runtime to compact. The runtime's own compaction is left on, at its defaults. Hephaestium records that it happened (see below), so that a run that was compacted three times is visible as such and can be compared with one that was not. Summarising here would make Hephaestium responsible for what a summary loses, and a model's summary of its own work cannot be checked against anything.

### When a subagent may be used

Subagents stay off unless a person switches them on for a repository (ADR 0047). The context reason is a second one for leaving them off by default: a subagent has a context of its own, so what it read is not in the parent's, and its requests are counted in the run's totals and in its peak. Where they are on, the policy is the one the prompt already states for reach (what a subagent reports is data), and no run is told to use one. Whether to encourage them, because they keep the parent's context small, is a question for the measure below and not decided here.

### What is recorded for each run

The run record carries `context_use` (`contextUse` in the record's JSON, `context_use` in the proto and on the API), a message made from the runtime's own stream:

| Field | Meaning |
| --- | --- |
| `requests` | the model requests that reported usage, each counted once however many lines it was written over |
| `peak_input_tokens` | the largest single request's input, counting uncached, cache-creation and cache-read tokens |
| `input_tokens`, `cache_creation_tokens`, `cache_read_tokens` | each summed over the requests |
| `cache_read_share` | cache-read tokens as a share of all input tokens summed over the requests; absent when no input was reported |
| `compactions` | how many times the runtime reported that it compacted the conversation |

What the stream does not say stays unknown, and unknown is never a zero:

- The whole `context_use` message is absent when no request of the run reported usage, as for a runtime that gives none or a record kept before this was recorded. Every number in a present message was reported.
- `compactions` is the count of `system` lines with subtype `compact_boundary`, the runtime's report that it compacted (its metadata names the trigger, `auto` or `manual`, and the size before). The shape was read from the runtime's own event schema in the shipped binary, and not observed in a recorded run: no recorded run of ours is long enough to have compacted. A runtime that does not emit the event reports zero compactions that the record cannot tell from none, so a figure of zero is read as "none reported" and never as a proof that none happened. Where the adapter has no way to see compactions at all (the stand-in and any other runtime) the whole message is absent.
- A request of a subagent is counted like any other and is in the peak. The peak is therefore the largest context any agent of the run held, and not the main conversation's alone.

`cache_read_share` is derived from the sums beside it and is stored so that every reader computes it the same way and no reader divides by zero differently.

### What a change of policy is measured against

A change to what is given up front, to what persists, to whether subagents are encouraged, or to the runtime's compaction settings is not made on belief. It is run on the replay corpus as two arms, paired on the same tickets and starting state, and decided on the paired difference with its uncertainty, over these measures, each taken from the run record:

1. context peak (`peak_input_tokens`), median and highest;
2. compactions per run (counted only over runs where the figure was reported);
3. cache hit share (`cache_read_share`);
4. cost, in the units the ledger holds, never summed across units;
5. delivery: whether the run completed, passed its gates and was approved, as the record's outcome and gates say.

A policy that lowers the peak and the cost and does not lower delivery is better; one that lowers the cost and delivery together is not. A change that improves none, or that cannot be measured because the arms' records lack the figures, is not made.

The interface the comparison reads is the run record. Each replay run produces a result row carrying, beside the run's outcome and costs, the run's `context_use` as recorded: the six fields above, any of which, and the whole message, may be absent. A reader treats absent as unknown and leaves the run out of that measure; it does not fill it with a zero or an average. This decision builds nothing of the comparison and depends on none of it.

### What this does not decide

Which policy is best. This sets down the one in force and the means to compare another; it does not claim the present one is the right one. It also does not set a ceiling on context size or an action when it is reached: with only a few runs measured, a threshold would be a guess. It does not decide a memory the agent writes for its successor (rejected above, to be revisited only with a measure), the runtime's compaction thresholds, or how a person reads these figures on the dashboard beyond showing them on the run's page.

## Consequences

- The stream parser now reads the usage of each assistant message and the compaction event, which it ignored. A line of either kind that the runtime shapes differently is not counted, and the figure is lower than the truth, not invented.
- Runs recorded before this have no `context_use`, and a comparison across the change leaves them out.
- Compaction is visible and not controlled. If measures show runs losing delivery after compaction, the response is a new decision with its own comparison.
