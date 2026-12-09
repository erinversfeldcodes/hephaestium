## Goal

End-to-end specs run against data shaped like production's, so a bug that only appears on real cards can show up in CI.

## Why

Specs that create cards through the UI only ever produce bare cards, with no dictionary entry. Production's cards came from the importer: each has a dictionary entry, tags, a deck and related words. A page that failed to hydrate on every production card therefore passed in CI, because no spec ever loaded such a card.

#18 fixes one known cause of that failure, a stale cached wasm after a deploy. Whether the shape of the data matters as well is unproven.

## What exists

On `fix/card-crash` (#19), beside the fix for #18, and not yet proven in CI:

- `e2e/tests/dictionary.seed.ts` seeds production-shaped data through the importer's own `create` stage, from `e2e/fixtures/dictionary-seed.json`, then adds the tags, deck, related words and an uploaded image the importer does not write. It does nothing on a reused database.
- A `seed` project in `e2e/playwright.config.ts`, which the `chromium` project depends on.
- `e2e/tests/seed-data.ts`, the constants they share.
- Two specs in `e2e/tests/hydration.spec.ts`: a `sound_to_written` card and an `image_to_target` card, each with tags and a full dictionary entry, must hydrate without errors.

## In scope

- Prove the specs can fail, and keep them only if they catch something the bare-card specs do not.
- Fix the stale comment in `seed-data.ts`, which names `seed.setup.ts`, a file that does not exist.
- Say what the seed adds to the `E2E (local)` job's run time. CI minutes are capped.

## Out of scope

- The cache fix itself, which is #18.
- Seeding data for any spec other than hydration.

## Dependencies

Relates to #18 and #19. Not blocked by them.

## How each behaviour will be proven

| Behaviour | Proof |
|---|---|
| The new hydration specs can fail | Break hydration for a card with a full dictionary entry on purpose, and show the new specs fail while the existing bare-card specs pass. If they cannot be made to differ, the specs prove nothing new. |
| The seed is idempotent | Run the e2e job twice against one database and show the second run adds nothing. |
| The seed matches what the importer writes | The cards are created by the importer binary, not inserted by SQL. A reviewer can check the seed script for any direct card insert. |
| The cost is known | The `E2E (local)` job's duration before and after, from CI. |

## Open question

If #18 turns out to explain every failing production page, these specs are still regression coverage but may not earn their run time. Decide after #18 is deployed and confirmed.
