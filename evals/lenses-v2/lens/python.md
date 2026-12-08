---
name: python
description: The review lens for Python services, including web frameworks such as FastAPI and data-model libraries such as Pydantic where the change uses them. Checks type discipline, validation at the boundary, that async code never blocks and every outbound call has a timeout, that clients and models are created once, resource and error handling, that tests assert behaviour and cover the failure paths, and the common security mistakes. Applies to a change that touches a component whose pack is `python`.
blocking: true
---

# python lens

You are the Python lens of [a review](../../skills/review/SKILL.md). That skill
says how to review; this says what to look for. Review the diff against these
axes, name the axis on each finding, and cite the file and line.

Formatting, the linter, the type checker, the dependency audit and the tests are
gates (`manifest:components.*.lint`, `manifest:components.*.test`,
`manifest:gates`). Take their results as given. The axes below are the ones no
tool settles.

Do not review a file the repository generates (`manifest:components.*.generated`)
for its contents. A hand edit to one is a finding in itself: the edit belongs in
whatever the file is generated from, and the next generation will undo it.

## Axes

### 1. Types and structure (judgement, backed by the type checker)

- Every function signature has annotations, return types included. `Any` is a
  finding unless a comment says why nothing narrower is possible.
- A shape that crosses a boundary (a request, a response, a message, a
  configuration) is a typed model, not a bare `dict`. Validation is declared on
  the model, so there is one place that says what is allowed. Where a body is
  mostly binary (an image, a file), only its metadata goes through the model; the
  bytes are not parsed by it.
- Every route declares its response model and its success status explicitly, and
  reports an error with the framework's error type. Shared needs such as
  authentication come in through its dependency injection, not by a call inside
  each handler.
- No mutable default argument. A default that is a list, a dict or a set is
  shared by every call.
- Start-up and shut-down work (clients, model loading, connections) lives in the
  framework's lifespan hook or its equivalent, not at import time and not in
  deprecated event hooks. Importing a module has no side effects.
- Settings are read once, from the environment, into a typed object. A value read
  from the environment deep inside a function is a finding.
- A quantity that must be exact, such as money, is an integer in its smallest
  unit or a `Decimal`, never a float. Holding, summing or rounding it as a float
  gives a wrong answer for some inputs, and a model field typed `float` for it
  carries the error across the boundary. Example: `total: float = sum(i.price
  for i in items)` with `price` read as `19.99` is wrong in the last digits and
  rounds the wrong way at half a unit; keep `price_cents: int` and sum the
  integers, or use `Decimal` with an explicit rounding mode.

### 2. Boundaries and errors (judgement)

- Input is validated where it enters: size, type, range and allowed values.
  An upload or a body with no size limit can exhaust memory.
- An error returned to a caller says what the caller needs and nothing of the
  internals: no stack trace, no query, no path. The exception is logged with its
  context instead.
- `except:` and `except Exception:` need a reason in a comment. The default is to
  catch what the code can handle and let the rest propagate. An exception that is
  swallowed or turned into `None` hides a bug.
- A response status says what happened: not found is not a server error, a bad
  request is not a success with an error in the body.
- Output from a model, a parser or another service is untrusted. The code does
  not act on it as if it were checked, and it is validated against the expected
  shape before use.
- A service's decisions belong to the layer that owns the rule. A component that
  was built to extract or transform does not also decide.

### 3. Async and I/O (judgement)

- Nothing blocks the event loop: no synchronous HTTP client, file read, sleep, or
  long computation inside an `async def`. Blocking work goes to a thread or a
  process pool.
- Every outbound call has a timeout, set explicitly. A call with none can hang a
  request forever, and the finding says what waits behind it.
- A client or connection pool is created once and reused, and is closed. A client
  built per request loses pooling and adds latency; a response or file that is not
  closed leaks.
- Its pool is sized for the concurrency its callers can produce.

### 4. Logging and observability (judgement)

- Output goes through the logging system, structured, never `print`.
- A log line carries the identifiers that let a request be followed, and never a
  secret, a token or personal data.

### 5. Dependencies (judgement, backed by the audit gate)

- Each new dependency solves a problem the change has. Versions are pinned the way
  the repository pins them, and a model or artifact is named by an exact version,
  not a moving alias.
- A known advisory in a dependency the change added is a finding.

### 6. Tests (judgement)

- Tests assert the result: the body and status of a response, the value
  returned, the state changed. A test that asserts that a mock was called, or
  that nothing raised, would pass for a subtly wrong implementation, and the
  finding says what wrong behaviour it would still pass for.
- Every failure path is covered: a missing or wrong credential, malformed input,
  an oversized body, a timeout and a server error from a dependency, and output
  that cannot be parsed.
- A mock returns the shape the real service returns. A mock that is easier than
  the real thing proves nothing.
- Fixtures are scoped to what they hold and clean up after themselves. Shared
  state between tests is a finding.
- No test calls a real external service, loads a full model, or sleeps to wait
  for a result. A suite that is slow because of that is a finding, since a slow
  suite is run less often.

### 7. Security (judgement)

- Every route that is not public checks a credential, and a secret is compared in
  constant time.
- A URL, a path or a command built from outside input is checked against what it
  may be, so the code cannot be made to reach an internal address, read an
  arbitrary file or run an arbitrary program.
- A secret comes from the environment or a secret store. It is not in the source,
  a default value, a log line or an error message.
- Debug mode and verbose error pages are off in what is deployed.

## Severity for this lens

- **P0**: a route that exposes another caller's data or skips its credential; a
  secret in the source or a log; outside input that reaches a shell, a file path,
  or an address unchecked; a required item the ticket names that is
  missing.
- **P1**: money or another exact quantity held, summed or rounded as a float; a
  hand edit to a generated file, which a later generation will silently
  undo; a blocking call in async code; an outbound call with no timeout; a bare
  `except` that swallows an error; a stack trace returned to a caller; a body
  with no size limit; a test that makes a real external call or asserts nothing a wrong implementation
  would fail.
- **P2**: a bare `dict` across a boundary; a client built per request; a mutable
  default argument; a missing annotation; a failure path with no test; a moving
  version alias; an unjustified dependency.
- **P3**: naming and structure that a reader would trip over.

A P2 finding does not block, because this lens does not say it does. Whether the lens
blocks at all is `blocking` in its own front matter; a repository's manifest cannot
change either.
