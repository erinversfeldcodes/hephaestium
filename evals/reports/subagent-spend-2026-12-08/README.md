# Does the runtime's reported cost, and its budget cap, cover a subagent?

Date 2026-12-08. Runtime: Claude Code 2.1.339, model `sonnet` (resolved to `claude-sonnet-5-5`). Two paid runs, total spend $0.3221 (bound $2.00).

## What ran

Scratch directory of four small text files (no git repository: the sandbox refused git outside the worktree, and the repository is not part of the question). Command, as the executor starts the runtime (`crates/executor/src/claude_code.rs`, `plan`):

`claude -p --output-format stream-json --verbose --no-session-persistence --permission-mode dontAsk --allowedTools "Task Read Grep Glob" --model sonnet [--max-budget-usd N] "<prompt>"`

Prompt (short): use the Task tool exactly once, with a subagent, to read every file in the directory and summarise each in one sentence; do nothing else; answer with only `done`.

| Run | Cap | Result subtype | `total_cost_usd` | Exit |
|---|---|---|---|---|
| 1 | none | `success` | 0.19146 | 0 |
| 2 | `--max-budget-usd 0.12` | `error_max_budget_usd` (`terminal_reason: budget_exhausted`) | 0.130666 | 1 |

Files here: `run1-result.json`, `run2-result.json` (the `result` lines, one timestamp field removed), `run1-usage-lines.jsonl`, `run2-usage-lines.jsonl` (the `usage` of the assistant lines that matter, with their markers). The full streams are not kept.

## How the runtime marks a subagent

Every line a subagent produces carries `parent_tool_use_id` equal to the id of the main agent's tool call and an `agent_id`; the main agent's lines have `parent_tool_use_id: null`. Excerpt (run 1): the main agent's first line is an `assistant` line whose only content is a `tool_use` named **`Agent`** (not `Task`; the `init` line lists `Task`, and `--allowedTools Task` worked; `crates/executor/src/tool.rs` maps both names to a subagent). The subagent's lines then follow with `"parent_tool_use_id":"toolu_01L2MEAtvEHiyPuXKJoAS5pf","agent_id":"a4c12c2e63a50edbb"`.

## (a) Is a subagent's spend in `total_cost_usd`?

Yes, in this runtime version. Run 1 evidence, from the `result` line:

- The top-level `usage` of the result line is the main agent's alone: input 4, cache read 47,096, cache creation 21,378, output 251. It equals the sum of the main agent's own assistant lines in the stream (cache read 13,439 + 33,657; cache creation 20,218 + 1,160).
- `modelUsage` for the run, which is what `total_cost_usd` ($0.19146, equal to `costUSD`) is made from, is larger: input 12, cache read 129,748, cache creation 50,962 (29,584 at 5 minutes, 21,378 at 1 hour), output 1,899.
- The difference is the subagent: cache read 82,652, cache creation 29,584 (all of the 5-minute creation), input 8, output about 1,650. The subagent's own lines in the stream show the same kind of tokens (cache creation 25,334 + 3,069 + 512, about 28.9k, and cache reads of 25k to 28k per call). So the total counts the subagent's tokens, and by tokens the subagent is the larger part of the run (most of the output, most of the cache reads and all of the 5-minute cache writes; the main agent holds the 21k of 1-hour cache writes, which are priced higher per token). The result line gives no price per token, so I do not give a dollar split.

Run 2 shows the same: result `usage` cache creation 18,227 and cache read 15,452 (main, one turn), `modelUsage` cache creation 36,691 and cache read 50,760, so about half of that run's tokens are the subagent's.

## (b) Does `--max-budget-usd` stop a run whose cost is mostly the subagent's?

Yes. Run 2 had a cap of $0.12. The main agent's one turn cost less than that (a prompt and a tool call); the cap was crossed inside the subagent: the stream shows the subagent's first turn (a `Bash` call, denied by `dontAsk`), then `{"type":"result","subtype":"error_max_budget_usd","terminal_reason":"budget_exhausted","is_error":true,"errors":["Reached maximum budget ($0.12)"]}`, with `subagent_stats.completed: 0`. The subagent was cut off before it read any file ("Stopped before reading any files, because the remaining budget (about $0.002 of $0.12) is too small", from its notification). The run ended at $0.1307, over the cap by $0.0107, about the size of the call that crossed it: the cap is checked between model calls, so a run can end over the cap by about one call.

## What this does not show

- One runtime version, one model, one subagent, a tiny job. Several parallel subagents, nested subagents (`max_depth` was 1) or a background subagent were not run.
- Whether the cap stops a subagent in the middle of one very long call, or counts a background subagent that outlives the main agent.
- The overshoot is one call here; a subagent making a large call could overshoot by more.
- The dollar split between main and subagent (the line gives tokens, not prices).
- The scratch directory was not a git repository.

## What the executor's own enforcement does

`crates/executor/src/agent.rs` (about line 493) adds a cost to its running total only from a cost event, and the only cost event the Claude adapter makes comes from the `result` line's `total_cost_usd` (`claude_code.rs`, `result`). The executor therefore sees the cost once, at the end of the run, and can compare it to the budget only then; it cannot stop a run in the middle by its own count. The runtime's `--max-budget-usd` is the only mid-run stop, and this check shows it covers a subagent. The executor's check after the run is a second line that records the over-budget reason (`over_budget`), which fits run 2 (a total of 0.1307 against a cap of 0.12). Nothing in the code needs to change for the case measured here. If the runtime's behaviour changed so that a subagent's spend was left out of the total, the executor would have to count it itself, from the subagent's own `assistant` lines (marked by `parent_tool_use_id`) and a price per token, because it has no other view of it; that is not built and is not proposed.
