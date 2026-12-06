# Dashboard

A single-page app the control plane serves. `npm run dev` runs it against a control plane at `HEPH_DASHBOARD_API` (default `http://localhost:4000`).

| Command | What it checks |
| --- | --- |
| `npm run typecheck` | Types, including the browser tests |
| `npm test` | Logic and markup, in jsdom (vitest) |
| `npm run test:browser` | Keyboard, theme and layout, in Chromium (Playwright) |

The board is the dashboard's home (`/`, and `/board` still works); the ticket list is removed. See [the decision](../docs/adr/0050-the-dashboards-home-is-the-board-and-its-ticket-list-is-removed.md).

A run is described by what it did (queued, running, finished, failed, cancelled) and a ticket by where it stands (waiting, in flight, needs you, shipped, abandoned); where the design prototype's words differ, the words built in `src/runwords.ts` and `src/ticketstate.ts` win.

## Browser tests

They build the dashboard, serve it, and answer the control plane's API from `src/fixtures.ts` by intercepting requests, so no control plane, database or login is needed. For each page (board, ticket, run, spend, workers), in the light and dark theme (by the browser's preference and by the page's own `data-theme`) and at 1280px and 390px, they check that Tab reaches every control in order with a visible focus, that each control works from the keyboard, that nothing scrolls sideways, and that axe finds no serious or critical violation. The Workers page's token flow is also run by keyboard alone, with the clipboard allowed and refused. `browser/planted.spec.ts` shows each check refusing a planted fault.

First time only: `npx playwright install chromium`. Then `npm run test:browser`; add `-g "workers, dark-setting, 390px"` to run one. A screenshot of each page, theme and width is written to `browser-screenshots/`, and CI keeps them as the `dashboard-screenshots` artifact. A failed test leaves a trace in `browser-results/`, opened with `npx playwright show-trace`.

A browser run never reuses a server that is already running: it builds the dashboard afresh and serves it on port 4173, or on `DASHBOARD_PORT` where two runs must not meet. A test is not run again on a person's machine, so a flake is seen; on CI it is run once more for the trace, and a test that then passes fails the run as flaky.

`src/contract/` holds what the control plane really sends for each read the dashboard makes, written by `control-plane/test/control_plane/api/contract_test.exs` (`UPDATE_CONTRACT=1 mix test test/control_plane/api/contract_test.exs` writes them again) and read by `src/contract.test.ts` with the client's own parsers. The rest of the dashboard's tests write the answers they expect from their own fixtures, so these are the only ones that can show the control plane and the dashboard disagree.

When you write a ticket, write a requirement about keyboard, a theme or a layout as "a browser test shows ...", so that it can be settled on a named test and not on someone looking. See [the decision](../docs/adr/0040-the-dashboard-is-tested-in-a-real-browser-against-fixture-data.md).
