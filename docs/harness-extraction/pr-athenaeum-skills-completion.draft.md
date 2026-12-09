Closes #8

## Goal

Move three more portable skills across from The Stacks, following the conventions settled with `scope-request`.

## Approach

| Skill | Source | What it asks |
|---|---|---|
| `feature-completeness` | skill of the same name | Is each story built end to end, and driven live, before asking whether it is tested? |
| `verify-and-followup` | skill of the same name | Run the verification the change needs, report each result with evidence, track what is left. |
| `completion-audit` | skill of the same name, and `standards/completion-bar.md` | Try to prove the work is not done; clear it only when that fails. |

Each keeps the method of the original and drops what another repository would disagree with: ticket numbers, module and stack names, the tools of one agent runtime, and commands. Commands and documents are named through the manifest (`manifest:components.*.test`, `manifest:gates.*.run`, `manifest:docs.stories`). Incidents stay as lessons without their numbers.

## Decisions to look at

- **The completion bar is not a separate file.** Its ten items are the sweep in `completion-audit`, so there is one home for them. In The Stacks the bar and the skill that enforces it are two files that have to be kept in step.
- **`completion-audit` item 7** (a kind of review deferred to one that never ran) is written in terms of review lenses and a verdict pinned to a commit, not The Stacks' named reviewers. That is the shape the review fan-out in Hephaestium will enforce, and the skill will lose the sentence when it does.
- **Layers of behaviour.** The original walks a fixed list of 13 test layers. Here the skill names the kinds of layer a system tends to have and asks for each that applies to be validated or marked not applicable with a reason. The fixed list is a stack matter and arrives with `test-audit`.
- **`verify-and-followup` loses the gate choice.** It was a list of recipes for one stack; it now reads the manifest.

## Verification

- `scripts/check-skills.py`: `4 skills, each named for its directory and citing only declared manifest keys`.
- Link check: `checked 17 relative links, all resolve`. With a planted skill linking to `../test-audit/SKILL.md`, which has not been moved, it exits 1 and names the file, so a skill cannot cite one that does not exist.
- A search of all three for terms specific to The Stacks or to one agent runtime (product names, stacks, `just`, `mix`, runtime tool names, ticket numbers, document paths) found one match, the word "just" in "not just isolation".
- Not verified: that an agent following these versions behaves as well as one following the originals. Nothing measures that yet; it is what the replay corpus is for.

## Out of scope

- `test-audit` and `write-validation-test`, which depend on a list of test layers. A way for a repository to declare its own layers does not exist in the manifest and nothing reads one yet.
