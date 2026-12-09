## What this adds

`.athenaeum/` and `.claude/skills/`, so that the agents working on this repository read its gates and skills from one place instead of guessing.

- `.athenaeum/manifest.toml`: the four components (`domain`, `importer`, `web`, and the platform files) and three gates, `format`, `lint` and `test`, each wrapping the existing `just` recipe and applying only to the paths that matter.
- `.athenaeum/lock.toml`: pins [Athenaeum](https://github.com/erinversfeldcodes/athenaeum) at `v0.7.0`, by tag and by the commit it resolved to, and names four skills: `scope-request`, `feature-completeness`, `verify-and-followup` and `completion-audit`.
- `.athenaeum/skills/`: copies of those four skills, committed so that a change to one is a reviewable diff.
- `.claude/skills/<name>`: relative links to those copies, which is where Claude Code looks.
- `.athenaeum/README.md`: what the directory is, and not to edit `skills/` by hand.

Nothing existing is changed. No application code, workflow or dependency is touched.

## How it was checked

All with `heph`, Hephaestium's command-line tool, from a fresh clone.

- `heph manifest check`: `.athenaeum/manifest.toml: valid`.
- `heph sync` fetched `v0.7.0` over https and installed and linked the four skills. `heph sync --check` then reported `up to date`.
- `heph gate run format`: passed in 0.3 s, running the real `just fmt-check`.
- `heph gate run lint`: passed in 107 s, running the real `just lint`, a cold pedantic clippy build of the workspace for both targets.
- `heph gate run test`: **failed, and not because of this change.** In a fresh clone `just test` first fails on `DATABASE_URL must be set`. With a database up it runs 235 tests: 234 pass and 1 fails, `image_search::tests::real_providers_all_respond_to_a_search`, which panics with `PIXABAY_API_KEY must be set for this test to actually verify Pixabay connectivity`. CI supplies that key from a secret. nextest stops at the first failure, so about 75 of the 310 tests were not run, and I did not get past that. The gate result is `failed` with exit code 100, which is correct.

## What it does not do

- It does not run `heph` in CI. A job that runs `heph manifest check` and `heph sync --check` would catch a manifest that has gone stale or a skill that has been edited by hand.
- It does not add a `README` or `AGENTS.md`, and does not say how agents should work in this repository beyond the skills.

## To undo it

Delete `.athenaeum/` and `.claude/skills/`. Nothing depends on them.
