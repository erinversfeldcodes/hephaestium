import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { origin, prepare, themes } from "./pages";
import { endedRun, goneFinding, labelItems, queuedRun } from "./wire";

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

  test("keeps what one page was made to do to itself, so that a test's page does not meet what another's did", async ({ page, browser }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/workers", "Workers");
    const other = await browser.newPage();
    const alone = await prepare(other, origin, themes[0]);
    await alone.open("/workers", "Workers");
    const listed = (on: Page) => on.evaluate(async () => ((await (await fetch("/api/device-tokens")).json()) as { tokens: unknown[] }).tokens.length);
    const before = await listed(other);

    expect((await send(page, "/api/device-tokens", { headers: { "x-csrf-token": await token(page) }, body: { name: "mine" } })).status).toBe(201);

    expect(await listed(page)).toBe(before + 1);
    expect(await listed(other)).toBe(before);
    await other.close();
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

// A write the stand-in answers is held to the answer the control plane really gave, as the contract files
// keep it: the same status, and the same fields in the same words for a write that was made, and for a
// refusal an `error` that is text. A page tested against a stand-in that said something else would be
// tested against a control plane that does not exist.
const keptAnswer = (name: string) =>
  JSON.parse(readFileSync(fileURLToPath(new URL(`../src/contract/${name}.json`, import.meta.url)), "utf8")) as { readonly status: number; readonly body: Record<string, unknown> };

const queuedId = "q-1";
const [offered] = labelItems;

test.describe("the stand-in answers the labelling queue as the control plane did", () => {
  const keptQueue = (name: string) =>
    JSON.parse(readFileSync(fileURLToPath(new URL(`../src/contract/${name}.json`, import.meta.url)), "utf8")) as Record<string, unknown> & { readonly item: Record<string, unknown> };
  const queue = (page: Page) => page.evaluate(async () => (await fetch("/api/labels/queue")).json() as Promise<Record<string, unknown> & { item: Record<string, unknown> | null }>);

  test("offers an item with the fields it kept, and after a label counts it and offers the next", async ({ page }) => {
    const shown = await prepare(page, origin, themes[0]);
    await shown.open("/labelling", "Is this finding right?");

    const before = await queue(page);
    const keptBefore = keptQueue("label_queue");
    expect(Object.keys(before).sort()).toEqual(Object.keys(keptBefore).sort());
    // The dashboard reads some of the fields of an item, not all; each it reads is one the control plane sent.
    expect(Object.keys(keptBefore.item)).toEqual(expect.arrayContaining(Object.keys(before.item ?? {})));
    expect([before["labelled"], before["remaining"]]).toEqual([keptBefore["labelled"], keptBefore["remaining"]]);

    const written = await send(page, "/api/labels", { headers: { "x-csrf-token": await token(page) }, body: { kind: offered!.kind, id: offered!.id, call: "pass" } });
    expect(written.status).toBe(200);

    const after = await queue(page);
    const keptAfter = keptQueue("label_queue_after_label");
    expect(Object.keys(after).sort()).toEqual(Object.keys(keptAfter).sort());
    expect(Object.keys(keptAfter.item)).toEqual(expect.arrayContaining(Object.keys(after.item ?? {})));
    expect([after["labelled"], after["remaining"]]).toEqual([keptAfter["labelled"], keptAfter["remaining"]]);
    expect(after.item?.["id"]).not.toBe(before.item?.["id"]);
    expect(shown.answers.unanswered).toEqual([]);
  });
});

test.describe("the stand-in answers each write as the control plane did", () => {
  const writes: readonly (readonly [string, string, () => unknown])[] = [
    ["write_label", "/api/labels", () => ({ kind: offered!.kind, id: offered!.id, call: "pass" })],
    ["write_label_not_on_offer", "/api/labels", () => ({ kind: "finding", id: "no-such-thing", call: "pass" })],
    ["write_label_bad_call", "/api/labels", () => ({ kind: "finding", id: "no-such-thing", call: "maybe" })],
    ["write_mark", "/api/findings/mark", () => ({ workload: "w-2", key: "k", wrong: true })],
    ["write_mark_unmarked", "/api/findings/mark", () => ({ workload: "w-2", key: "k", wrong: false })],
    ["write_mark_unknown", "/api/findings/mark", () => ({ workload: "w-2", key: goneFinding, wrong: true })],
    ["write_move", `/api/workloads/${queuedId}/move`, () => ({ to: "top" })],
    ["write_move_bad", `/api/workloads/${queuedId}/move`, () => ({ sideways: 1 })],
    ["write_cancel_queued", `/api/workloads/${queuedRun}/cancel`, () => ({})],
    ["write_cancel_held", "/api/workloads/w-2/cancel", () => ({})],
    ["write_cancel_ended", `/api/workloads/${endedRun}/cancel`, () => ({})],
    ["write_reply", "/api/tickets/erinversfeldcodes/gazebolang/20/reply", () => ({ body: "Postgres." })],
    ["write_device_token", "/api/device-tokens", () => ({ name: "desktop" })],
    ["write_device_token_revoke", "/api/device-tokens/t-1/revoke", () => ({})],
  ];

  for (const [name, path, body] of writes) {
    test(`as it kept ${name}`, async ({ page }) => {
      const shown = await prepare(page, origin, themes[0]);
      await shown.open("/workers", "Workers");
      const kept = keptAnswer(name);

      const got = await send(page, path, { headers: { "x-csrf-token": await token(page) }, body: body() });

      expect(got.status).toBe(kept.status);
      const answered = got.body as Record<string, unknown>;
      if (kept.status >= 400) {
        expect(typeof answered["error"]).toBe("string");
        expect(Object.keys(answered).sort()).toEqual(Object.keys(kept.body).sort());
      } else {
        expect(Object.keys(answered).sort()).toEqual(Object.keys(kept.body).sort());
        // Fields that say what was done are the control plane's words; the ones that differ by the thing made are not compared.
        for (const field of ["marked", "moved", "labelled", "revoked", "state", "commented", "approved"]) {
          if (field in kept.body) expect(answered[field]).toEqual(kept.body[field]);
        }
      }
      expect(shown.answers.unanswered).toEqual([]);
    });
  }
});
