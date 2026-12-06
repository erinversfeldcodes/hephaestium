Closes #6

## Goal

Move `scope-request` across from The Stacks as the first skill, and settle the conventions every later skill follows.

## Approach

- `skills/README.md` states the conventions once: the layout, how a skill refers to the manifest (`manifest:docs.architecture`, never a path), how it refers to another skill (a link, which the link check verifies), and what it does when nobody can answer a question.
- `skills/scope-request/SKILL.md` keeps the method of the original: investigate the code, investigate the documents, right-size, ask only what changes the outcome, write the brief.
- `scripts/check-skills.py` fails a skill whose name does not match its directory, that has no description, or that cites a manifest key the schema does not declare. It is part of the required `ci` check.

## What changed from the original

| In The Stacks | Here | Why |
|---|---|---|
| Named document paths | Manifest keys | A skill does not know where a repository keeps anything. |
| "More than 3 controllers, 2 endpoints, about 300 lines" | One concern, components that could change one at a time, about 300 lines | Controllers and endpoints are units of one stack. |
| `AskUserQuestion`, an `Explore` agent | "Ask the maintainer", "a subagent if you have one" | Those are tools of one agent runtime. |
| Always asks the human | Asks if someone can answer; otherwise stops and ends with the questions and a recommended default for each | A workload may run with nobody there. |
| Names `create-issue` and `write-validation-test` | Names neither | They have not been moved yet, and a skill may not cite one that does not exist. |

One addition: a recorded decision is treated as a constraint, and a request that contradicts one is raised, not worked around.

## Verification

- The check was shown failing on a planted skill: wrong name, two undeclared keys (`docs.roadmap`, `gates.*.retries`), and a directory with no `SKILL.md`. It did not flag the two declared keys in the same file. Removed afterwards.
- `check-skills.py`: `1 skills, each named for its directory and citing only declared manifest keys`.
- A search of the skill for terms specific to The Stacks or to one runtime found none.
- `actionlint` and the link check are clean.
- Not verified: that an agent following this skill scopes as well as one following the original. Nothing measures that yet; it is what the replay corpus is for.

## Out of scope

- The other five portable skills.
