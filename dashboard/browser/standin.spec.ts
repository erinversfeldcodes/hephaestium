import { expect, test, type Page } from "@playwright/test";
import { origin, prepare, themes } from "./pages";

// The stand-in for the control plane is what every other browser test stands on, so it is held to the
// control plane's own rules: a write without its token is refused, a label names its kind, a write
// from before a reset does not land after it, and quiet means nothing is still in flight.

type Sent = { readonly status: number; readonly body: unknown };

/** A request the page itself makes, with the headers given, as a control of the page would make it. */
async function send(page: Page, path: string, init: { readonly headers?: Record<string, string>; readonly body?: unknown } = {}): Promise<Sent> {
  return page.evaluate(
    async ([path, headers, body]) => {
      const response = await fetch(path, { method: "POST", headers: { "content-type": "application/json", ...headers }, body: JSON.stringify(body) });
      return { status: response.status, body: await response.json().catch(() => null) };
    },
    [path, init.headers ?? {}, init.body ?? {}] as const,
  );
}

const token = (page: Page) =>
  page.evaluate(async () => ((await (await fetch("/api/csrf")).json()) as { csrfToken: string }).csrfToken);

test.describe("the stand-in for the control plane", () => {
  test("refuses a write that has no token, or one that is not the one it gave out", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/workers", "Workers");

    const without = await send(page, "/api/device-tokens", { body: { name: "laptop" } });
    expect(without.status).toBe(403);
    const wrong = await send(page, "/api/device-tokens", { headers: { "x-csrf-token": "guess" }, body: { name: "laptop" } });
    expect(wrong.status).toBe(403);
    const given = await send(page, "/api/device-tokens", { headers: { "x-csrf-token": await token(page) }, body: { name: "laptop" } });
    expect(given.status).toBe(201);
    // The two refusals are on the record, so a test that ends with none fails if its page was refused.
    expect(shown.answers.unanswered).toHaveLength(2);
  });

  test("refuses a write sent before a reset when it lands after it, and does not apply it", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/workers", "Workers");
    const stale = await token(page);

    shown.answers.reset();

    const late = await send(page, "/api/device-tokens", { headers: { "x-csrf-token": stale }, body: { name: "late" } });
    expect(late.status).toBe(403);
    const listed = await page.evaluate(async () => ((await (await fetch("/api/device-tokens")).json()) as { tokens: unknown[] }).tokens.length);
    const fresh = await send(page, "/api/device-tokens", { headers: { "x-csrf-token": await token(page) }, body: { name: "fresh" } });
    expect(fresh.status).toBe(201);
    expect(await page.evaluate(async () => ((await (await fetch("/api/device-tokens")).json()) as { tokens: unknown[] }).tokens.length)).toBe(listed + 1);
  });

  test("takes a label only when it names its kind, the thing and the call", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/labelling", "Is this finding right?");
    const csrf = { "x-csrf-token": await token(page) };

    expect((await send(page, "/api/labels", { headers: csrf, body: { id: "w-4:1f2e3d4c", call: "pass" } })).status).toBe(400);
    expect((await send(page, "/api/labels", { headers: csrf, body: { kind: "finding", id: "w-4:1f2e3d4c", call: "maybe" } })).status).toBe(400);
    expect((await send(page, "/api/labels", { headers: csrf, body: { kind: "skill_followed", id: "w-4:1f2e3d4c", call: "pass" } })).status).toBe(404);
    expect((await send(page, "/api/labels", { headers: csrf, body: { kind: "finding", id: "w-4:1f2e3d4c", call: "pass" } })).status).toBe(200);
  });

  test("is quiet only once a request that is still being answered has been", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/workers", "Workers");

    // A slow answer, put in front of the stand-in's own.
    let answered = false;
    await page.route("**/api/device-tokens", async (route) => {
      await new Promise((done) => setTimeout(done, 600));
      answered = true;
      await route.fallback();
    });
    await page.evaluate(() => void fetch("/api/device-tokens"));
    await shown.answers.quiet();
    expect(answered).toBe(true);
  });

  test("is not quiet between a request that asked for a token and the write it was asked for", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/workers", "Workers");

    // The token is slow to arrive, and the write follows the moment it does: nothing is in flight between them
    // for longer than the page takes to send it, which is the gap a fixed wait guessed at.
    await page.route("**/api/csrf", async (route) => {
      await new Promise((done) => setTimeout(done, 400));
      await route.fallback();
    });
    await page.evaluate(() => {
      void (async () => {
        const { csrfToken } = (await (await fetch("/api/csrf")).json()) as { csrfToken: string };
        await fetch("/api/device-tokens", { method: "POST", headers: { "content-type": "application/json", "x-csrf-token": csrfToken }, body: JSON.stringify({ name: "late" }) });
      })();
    });
    await shown.answers.quiet();
    expect(await page.evaluate(async () => ((await (await fetch("/api/device-tokens")).json()) as { tokens: { name: string }[] }).tokens.some((t) => t.name === "late"))).toBe(true);
  });
});
