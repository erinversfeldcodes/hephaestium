# 0079. `heph watch` polls a run's events with a cursor, and a device token may read three routes

## Status

Accepted

## Context

A person should be able to follow a run from a terminal or a chat, read-only, without a browser. The control plane already keeps a run's normalised events in order, serves them a page at a time after a cursor (`GET /api/workloads/:id/events?after=`), and serves them as server-sent events (`.../events/stream`) to the dashboard. Both are behind the browser session. A person's terminal has no browser session; it has the device token its `heph worker` already uses, which until now was accepted only on the routes an executor writes with.

## Decision

- `heph watch` polls the existing events route with the last sequence number it saw, and so asks for each event once. It does not use the stream. A poll is a short ordinary request that a proxy, a retry and a test double all handle, ends when the run does, and needs no server-sent-events reader in the command; the cost is a delay of one interval (two seconds unless told otherwise) that a person reading a run does not notice. The stream remains the dashboard's.
- A device token is let into three reads, and only these: a run (`GET /api/workloads/:id`), its events, and its ticket (`GET /api/tickets/:owner/:name/:number`, which names the ticket's runs, so that a ticket number resolves to its newest). They are a route access of their own, `session_or_token`: a session is looked at first, and then a bearer token of a login that is still on the allowlist. A token reads what the same login's session reads from these routes, so the authorisation is the page's. Every other read, and every write that is a person's, still ignores a bearer token, and the writes an executor makes still ignore a cookie.
- The control plane sends the events whole to whoever may read them, because the dashboard needs them whole. `heph watch` leaves out what the run's page leaves out (a tool's input and what it returned, the workspace path, and the reason and question a finished run carries) and cleans the agent's text of terminal escapes, as the page does. That rule is written once in the command, from the page's own.

## Consequences

- A leaked device token can now read the events of every run its login may read, not only claim and write. Revoking it ends both, at once. A token is still no way to act as a person: it cannot cancel, reply, label or make a token.
- The rule that says what a person reads of an event is in two places, the dashboard's and the command's, and a change to one must be made to the other. A test in each holds its own side.
- A run's reading stays the same for both runtimes, because both write the normalised events.
