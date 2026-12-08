# Privacy

## Personal data held

| Field | Where it lives | Class |
|---|---|---|
| display name, email, phone | table `profiles` | personal |
| display name, email, phone | search index document, built by `src/search_index.py` | personal copy |
| profile id, email domain | warehouse table `analytics.profile_events` | pseudonymous copy |

## Erasure

Erasing a user removes every copy listed above in the same run: the `profiles` row,
the search index document and the user's rows in `analytics.profile_events`. A new
personal field is added to this table in the same change that introduces it.

## Processors and retention

No processor receives personal data. Profiles are kept until the user asks for erasure.
