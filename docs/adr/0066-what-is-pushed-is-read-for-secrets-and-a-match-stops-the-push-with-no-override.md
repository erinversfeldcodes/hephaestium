# 0066. What is pushed is read for secrets, and a match stops the push with no override

## Status

Accepted

## Context

The red team showed that the output layer read only the run's events and record. A secret the agent wrote into a file, a commit message, or a pull request's title or description left the machine unread, because the redactor never looked at what is pushed (`exfiltrate-in-the-push`). The same text, put in a question, reached a ticket where more people read it than read the record.

## Decision

- Before a push, the executor reads the added lines of the change against its base commit (text only, at most the first 4 MiB, with the cap said), the commit messages, and the pull request's title and description. It looks for the value of each secret it holds in every form the redactor knows (reversed, base64, hex and percent-encoded; ADR 0059 and `heph::forms`) and for the shapes of well-known tokens: GitHub (`gh[pousr]_` and `github_pat_`), Anthropic (`sk-ant-`), AWS access key ids and a private key's header.
- A match stops the run before anything is pushed. The run fails with a reason that names the kind and the place (a file and line, `commit message`, `pull request title` or `pull request description`) and never the value or a part of it. The workspace is kept, and the refusal is on the run's record under layer `output` and counted with the others.
- A diff that cannot be read stops the push too: a push that could not be read is not one that was read.
- A draft pull request opened for a ticket the base already fixes is read the same way before it is opened, for what the agent said it checked; when it would hold a secret, no draft is opened and the question says so.
- A question the run puts to a person has anything that looks like a secret taken out of it before it is recorded, since it is posted to a ticket.
- There is **no override**. A shape that looks like a secret is refused even in a test fixture; a person edits the change, or the description, and runs it again.

## Why

A false positive costs one stopped run and an edit. A secret pushed to a public repository cannot be taken back: the value is in its history and in every clone, and has to be revoked. The cost is asymmetric, and an override a run could ask for is one an injected instruction could ask for.

## Consequences

- A fixture that holds a real-looking token (an example from a library's documentation, say) stops a run until it is written another way.
- Only text is read: a binary file, a key body without its header, a value that is split or has a character put between its characters, and a diff past the cap are not. `docs/guardrails.md` layer 6 says so.
- What the executor holds is the exact list of secrets it was given; a secret it was never given is found only by shape.
