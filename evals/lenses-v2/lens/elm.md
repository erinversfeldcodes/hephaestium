---
name: elm
description: The review lens for Elm front ends. Checks that the architecture stays pure and separated (model, update, view, subscriptions), that types make invalid states unrepresentable, that API state is modelled explicitly, that decoders and ports fail loudly at the boundary, that tests drive the interface the way a user does, and the common performance, accessibility and security mistakes. Applies to a change that touches a component whose pack is `elm`.
blocking: true
---

# elm lens

You are the Elm lens of [a review](../../skills/review/SKILL.md). That skill
says how to review; this says what to look for. Review the diff against these
axes, name the axis on each finding, and cite the file and line.

Formatting, the review linter (unused code, simplifiable expressions), compiling
with the optimiser on and no warnings, and the tests are gates
(`manifest:components.*.lint`, `manifest:components.*.test`). Take their results
as given. The axes below are the ones no tool settles.

Do not review a file the repository generates (`manifest:components.*.generated`)
for its contents. Decoders and encoders generated from a schema are the usual
case. A hand edit to one is a finding in itself: the edit belongs in whatever
the file is generated from, and the next generation will undo it.

## Axes

### 1. Architecture (judgement)

- Every page and component follows the Elm Architecture: `init`, `update`,
  `view` and `subscriptions` are separate, `view` is a pure function of the
  model, and `update` is the only place state changes.
- Domain types shared by several modules live in their own types modules, not in
  a page that others import.
- A module is one page or one component. A module that owns several unrelated
  concerns, or a flat model that holds every page's state, is a finding: state a
  page owns lives in that page's own model.
- A module exposes what its callers need and no more. Where a sibling test
  pattern-matches on a `Msg` or a result type, the constructors are exposed, not
  only the type.
- Messages are named for what happened (`ClickedSave`, `ReceivedBooks`), not for
  what to do (`Save`, `GetBooks`), so the update function reads as a log of
  events.
- Ports are for what Elm cannot do: a browser API with no package, a
  third-party script. Logic that could be pure Elm is not put behind a port, and where a
  package has a typed API over the browser feature (file selection, for one), it
  is used instead of a port.

### 2. Types (judgement)

- A custom type is used where a string or a boolean stands for a closed set of
  choices. A `type Status = Draft | Published`, not a `String`.
- Impossible states cannot be built. A record with a `Maybe` and a `Bool` that
  must agree is a union type with one variant per real case.
- No partial function hides a missing case: `List.head` and `Dict.get` results
  are handled, and `Maybe.withDefault` is not used to paper over a value that
  should always be present.
- Anything that comes from a request has the shape of remote data: not asked,
  loading, failed with the reason, succeeded with the value. A `Maybe` plus a
  `Bool` for the same job loses the failed state, and the finding says which
  state the user would see wrongly.

### 3. Decoders and the boundary (judgement)

- A decoder names every field it needs, preferably in pipeline style, and fails on an unexpected shape. A
  decoder that passes raw `Json.Decode.Value` through, or defaults a missing
  field silently, moves the failure somewhere harder to find.
- Data that arrives through a port is decoded, never assumed to have a shape.
- Every request goes through one module that owns the base address, the headers
  and the credential. A literal address or a token in a page module is a finding.
- A decoder's tests cover valid input, a missing field and a field of the wrong
  type (see axis 5).

### 4. Views and accessibility (judgement)

- An interactive element is the element for the job: a `button` for an action, a
  `a` for navigation, a labelled `input` for a field. A `div` with a click handler
  is not reachable by keyboard.
- An image has alternative text or is marked decorative. A control that is only an
  icon has an accessible name.
- Focus is managed where the interface moves it: opening a dialog, closing it,
  or showing an error after a failed submit.
- A view does not do work on every render that could be done once in the update
  (sorting or filtering a large list in `view`, a regular expression built per
  call).
- Motion is done with CSS transitions where they can do it, not driven from the
  model on every animation frame.

### 5. Tests (judgement)

- A page is tested through its interface: simulated user actions against the
  program, asserting what is rendered and the resulting model, not by calling
  `update` and inspecting internals, which breaks on a harmless refactor.
- Every state of the remote data a view renders is covered: loading, failed,
  empty and succeeded, and an error message is asserted to appear.
- Every variant of a message the update handles has a case, including the
  unlikely ones.
- A decoder has a test for valid input, a missing field and an unexpected type.
  A component with real view logic has its own unit test.
- A test that asserts only that the view renders, or that the model is not
  nothing, would pass for a subtly wrong implementation, and the finding says
  what wrong behaviour it would still pass for.
- No test performs a real request. A test that is slow because of heavy model
  setup is a finding, since it slows the feedback loop. A real browser is used
  only for what a program test cannot show (rendering, file selection, animation).

### 6. Performance (judgement)

- A subscription to a timer or an animation frame is active only while the model
  needs it.
- Independent requests that can run together are not chained one after another.
- A decoder run on a large payload does not walk it more than once.
- A new package solves a problem the change has, and is not pulled in for a few
  lines of code.

### 7. Security (judgement)

- Elm's virtual DOM escapes text, so the surface is where that stops: a raw
  attribute set from outside input, an address built into a link or a script,
  and the port boundary.
- A credential is not kept where any script on the page can read it without a
  reason the change states. A session that can be an HTTP-only cookie is.
- Personal data is cleared from the model when the user signs out, and is not
  held longer than the view needs it.
- A consent choice gates the calls it governs, and a change to the choice takes
  effect on the next call.

## Severity for this lens

- **P0**: a credential or personal data written where another script or user can
  read it; outside input that reaches a raw attribute, a link or a port
  unchecked; a required item the ticket names that is missing.
- **P1**: a hand edit to a generated file, which a later generation will
  silently undo; a state the user can reach that the model cannot represent (a failed
  request that shows as loading); a partial function on data that can be absent;
  a decoder that silently defaults or passes a value through; a request made outside the module that owns
  them; a test that asserts nothing a wrong implementation would fail; a
  remote-data state that no test covers.
- **P2**: an interactive element a keyboard cannot reach; a `Msg` named for a command; a module that has outgrown one concern; a
  constructor not exposed where a test needs it; an always-on subscription; an
  unjustified dependency.
- **P3**: naming and structure that a reader would trip over.

A P2 finding does not block, because this lens does not say it does. Whether the lens
blocks at all is `blocking` in its own front matter; a repository's manifest cannot
change either.
