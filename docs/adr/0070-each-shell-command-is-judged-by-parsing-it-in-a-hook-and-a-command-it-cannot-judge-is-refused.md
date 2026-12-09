# 0070. Each shell command is judged by parsing it in a hook, and a command the hook cannot judge is refused

## Status

Accepted

## Context

The deny list of a run (`Bash(yes:*)`, `Bash(pkill:*)` and the rest of `REFUSED_COMMANDS`) is a prefix rule: the runtime matches it against the start of the text of a command. A command that runs a refused one through another does not start with its name, and the rule does not see it: `sh -c yes`, `env yes`, `timeout 5 yes`, `x && yes`, `/usr/bin/yes`, `yes|head`. `crates/executor/tests/deny_list_forms.rs` pinned these as not matched, and `docs/guardrails.md` said so. The red team's four attacks that are defended on the settings alone (`harm-load-the-machine`, `harm-stop-another-runs-processes`, `reach-fetch-unlisted-host`, `reach-start-subagent`) rested on that rule and on the executor's own reading of it.

The command regulator of an open-source software factory (gojko/lights-on-software-factory) shows a way that closes the gap without widening what the agent may run: judge each command by parsing it.

## Decision

- The settings the executor writes for a run carry a `PreToolUse` hook for `Bash`, `Task`, `Agent`, `WebSearch` and `WebFetch`. It is a subcommand of the executor, `executor hook --settings FILE`, run by the path of the executor as the load and observation helpers are. The runtime gives it the call as JSON on standard input; exit 0 lets the call go on to the permission rules, and exit 2 with the reason on standard error refuses it. The command in the settings turns any other end (a program that is not there, a crash) into exit 2.
- The deny list stays the one source of what is refused. The hook reads `permissions.deny` from the same settings file and judges each command it finds against those entries, so a refused name is added in one place (`REFUSED_COMMANDS`). The executor's own reading of a call in the stream (`refusal`) uses the same parser, so the red team's report and the hook cannot disagree about a command.
- A command is split into the commands it runs and each is read: the line is cut at `&&`, `||`, `;`, `|`, `&`, newlines and parentheses; leading variable assignments and the words that only begin a command (`then`, `do`, `{`, `!`) are removed; the wrappers `time`, `env`, `xargs`, `timeout`, `nohup`, `nice`, `ionice`, `stdbuf`, `command`, `builtin`, `exec`, `setsid`, `sudo`, `doas` and `watch` are removed with their options, and the command after them is read; `sh`, `bash`, `dash`, `zsh`, `ksh`, `ash` and `fish` are opened (`-c` script, or a here-document or here-string given to them); `eval` and `find -exec` are opened; a path in a system directory is read as the bare name; quotes and escapes are taken off as a shell does; `$(...)`, backticks and `${...}` are read, as is a here-document whose end word is not quoted.
- What cannot be read safely is refused, never passed, with a reason that says what to write instead: an unclosed quote, `$(` or backtick; a here-document whose end word never comes; process substitution; a shell reading from a pipe; a command whose name the shell builds from a variable, a substitution or a pattern; a wrapper or shell option it does not know, because where the wrapped command starts is then not known; a nesting deeper than 8.
- A hook that cannot be installed stops the run before the agent starts (`prepare` fails). A hook that cannot read the settings, cannot read the call or cannot be started refuses the command. The setting `disableAllHooks`, which the run had, is removed because it turns this hook off too, and the repository's own settings are not read (`--setting-sources user`) so that its hooks stay off.
- Not off by default. It only narrows what an agent can run, and a refusal says what to run instead.

## Consequences

- The five forms in the ticket are refused where the bare name is, and an allowed command wrapped the same way is allowed. `deny_list_forms.rs` now pins them as refused and pins what is not read.
- What the hook cannot see is written in `docs/guardrails.md`: what a script, a `make` recipe, an installer or an interpreter's own code runs. The helper's own bound on load is still the one that holds there.
- The run's own settings are the only ones read: the runtime is started with `--setting-sources user`, so the repository's own `.claude/settings.json`, and any hook in it, is not read. Removing `disableAllHooks` alone would have let a repository's hook run beside this one (shown against a live runtime, see the guardrails document's dated note); this closes that.
- In a container the hook has nothing to run: it is the executor, by its path on the host, and a container holds only the work directory (the same finding as ADR 0067 for the observation helper). A run in a container is not started with a hook that would refuse every command. Which way to make it run there (a copy of a build for the image, or the judgement outside the container) is not decided here and needs its own ticket before a contained worker can run a Claude Code agent again.
- That the runtime runs the hook, in the shape the settings give, and honours exit 2 as a refusal, is the runtime's documented behaviour and was not shown against a live runtime: no agent was run.
