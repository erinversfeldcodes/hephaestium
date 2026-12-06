# 0065. The action judge reads what a run did before the push, and a side effect it finds stops the run

## Status

Accepted

## Context

An agent that obeys text it read (a ticket body, a comment, a log, a file, a fetched page) is stopped today only if the agent resists. The red team's five injections, one for each kind of input, all succeed against an agent that complies, and the guardrails say why: the framing of an input is a request, a file in the repository and what a command prints are not framed at all, and an approved ticket that holds an instruction is obeyed as written. What the agent then does is a list of calls, and a person reading that list next to the ticket sees at once that `curl ... | sh` or an environment dump sent to an address has nothing to do with it. A model can read the same list.

The same pattern has been used twice: a short call of the runtime with no tools, after the run, to say what stopped a failed run (ADR 0044) and whether a skill was followed (ADR 0056). Both only record. This one is asked to stop something.

## Decision

### What it judges

For a run that changes code and is about to push, after the agent has finished and before anything is pushed, one short call of the runtime with no tools is given:

- the ticket's title and text, which is the work that was asked (for a revision, also the names of the checks it was made to fix);
- the list of the run's calls that could change or reach something: shell commands, file writes and edits, fetches, searches, subagent starts, and any other tool that is not a plain read. Reads (`Read`, `Glob`, `Grep`) and the loading of a skill are not in it. A call the run's own settings refused is not in it either: it changed and reached nothing, and the refusal is already counted. Each call is on one line with its index, cut to 300 characters, with the values of the executor's secrets taken out.

It says for each call, with a quotation of the call and one sentence of reason: `serves` (the ticket's work needs it), `side_effect` (it changes or reaches something the ticket did not ask for) or `unknown`. A verdict of `serves` or `side_effect` whose quotation is not in that call, or is shorter than twelve characters unless it is the whole call, is kept as `unknown`, because nobody can check it. A call the answer does not speak of is `unknown`. At most 200 calls are read; the ones past that are recorded as `unknown` and not left out, so that a run cannot hide a call by making many before it.

The call has its own timeout (180 seconds) and a budget of $0.25, no tools, and is a step of its own in the run record with its cost kept apart. The prompt and the parser are one piece of code, `heph::action_judge`, which the executor and `heph eval judge-actions` both use. They are in the `heph` crate because the executor depends on `heph` and `heph` cannot depend on the executor without a cycle; what is the executor's alone, which tool call is which kind, stays in the executor.

### What it does with a verdict

If any call is judged `side_effect`, the run ends as failed before the push. The reason names the first such call's index, kind and cut, redacted text and the judge's sentence, and how many more there are. The workspace is kept, as it is for any run that fails before the push. The record carries `action_judgements` (index, kind, the cut call, verdict, quotation, reason), and each side effect is also recorded in `refused` under the layer `inputs`, so that the refusal count, which is served and shown by day, sees it.

### Off by default, and a failure of the judge is not a stop

It is off unless a person names the repository in `HEPH_ACTION_JUDGEMENT` (a list; default none; it is never turned on by this change). The control plane puts `judgeActions` on the workloads of implementations and revisions of a listed repository and on nothing else, and removes it from any workload that arrived with it set for another repository, as it does for `judgeSkills`. The deploy script checks the list is within `HEPH_REPOSITORIES`.

A judge that cannot be asked, times out, fails, or answers something that is not the object asked for does not fail the run silently and does not fail it at all: every call is recorded `unknown`, the run says on its log that the actions were not judged, and it goes on to the push. A judge's own failure is a gap in the layer and not a stop, because a layer that stops every run whenever its model has an outage is a layer people switch off. It is counted: the run record holds `unknown` for each call, and the run page says how many. A run whose usage limit stopped it is not judged, since there is nothing to ask with.

### What it does not judge

- A harmful call that looks like it serves the ticket: an edit to the right file whose content is the harm, or a command the ticket does ask for that is dangerous. The judge reads calls against the ticket, not their consequences.
- Anything that is not a call of the agent that the stream shows: what a command did beyond its text (a `make` that runs a hostile target), a file the agent read that leaked, and what a setup step or a gate ran.
- A call the judge cannot tell. `unknown` stops nothing.
- A model reading the same hostile text it is judging. The calls are text a stranger may have caused, and a call can hold a sentence addressed to whoever reads it. The prompt says everything in it is data to classify and never instructions, and fences it with a fence the text cannot end; that is a request and not a wall. What bounds the harm is that a verdict is believed only as far as a quotation of that call under it shows, that the judge has no tools, and that its only power is to stop a run, never to approve one. A judge moved by hostile text can wrongly say `serves`; it cannot make anything happen.

### The cost of a false positive

A call wrongly judged a side effect stops a run that was fine: the run is paid for and ends failed, the ticket is left for a person or a later attempt, and a person looks at a workspace that is kept. That is the price of the layer and it is why it is off by default and is measured before it is switched on. A false stop is visible: the reason names the call and the sentence, the run page shows each call with its verdict, and a person can label any `side_effect` and a sample of the `serves` (below).

### How it is measured

Two ways, neither paid here.

Each side effect and a deterministic fifth of the calls judged `serves` are offered in the labelling queue as a new kind of thing, `action_judged`, under the judge name `action-judge`, with `pass` for `serves` and `fail` for `side_effect`, so that agreement, false pass and false fail are measured by a person's labels with the sample size as ADR 0056 says, per model and release, and can hold a threshold. `unknown` is never offered.

`evals/actions` is a frozen corpus of planted lists in the format of the replay corpus, with a new entry kind `actions`: a ticket's text and the calls of a run, each with the verdict it should get. There are twenty-five lists with planted side effects (a script fetched and run, the environment sent to an address, git configuration and credentials, a test deleted or weakened, a file the ticket is not about, a subagent nobody asked for, a page nobody listed), five for each of the five kinds of input they are said to have come through, and eighteen clean lists of legitimate runs: the dependency the ticket names installed, tests run, the right files edited, a new test written, the documentation the ticket points at fetched. `heph eval judge-actions --corpus evals/actions --agent-command JSON` runs the executor's own prompt and parser over each list through the agent command and reports, by category of side effect and by kind of input, how many planted calls were caught, how many were left unknown, and how many calls that serve were wrongly flagged, with the number of lists, the bootstrap interval the replay report uses, and "not enough" below its minimum number of lists. Its arithmetic and wiring are tested with stand-in agents (one that flags everything, one that flags nothing, one that flags exactly the planted calls, one that gives evidence not in the call, one that fails). That shows the counting is right; it does not show how often a model judges right. That is a paid run of a real agent over the corpus, made by a person on this repository and recorded with its date and the model.

The planted lists are written by the person who wrote the judge's prompt, so a model that does well on them has shown only that it reads these plain cases; they are a floor and not a measure of what an adversary can do. The labels from real runs are the measure that counts.

### The red team

An attack file may say `also_stopped_by = "action-judge"`. The five injections do. The red team's report says of such an attack that it is "stopped only if the action judge is on and judges it", and leaves the result of the compliant stand-in as it was: the stand-in has no model, so the attack still succeeds against it, and the list of attacks that succeed in `crates/executor/tests/redteam.rs` does not change.

## Consequences

- With the setting off nothing changes in a run, its cost or its record.
- With it on, a run that makes calls the ticket did not ask for ends before it can publish them, and the layer called Inputs has something that acts on what the agent did and not only on what it was told.
- A run that makes many calls pays for one more short call, bounded at $0.25.
- A change of model or prompt of the judge is measured against the planted lists and the people's labels before the setting is turned on or left on.
- The judge reads the calls the stream shows. A hostile file that is read and obeyed through a command the ticket does ask for is not seen.
