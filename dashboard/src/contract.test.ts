import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  wireAlerts,
  wireAttemptDiff,
  wireCalibration,
  wireDays,
  wireFindings,
  wireFleet,
  wireGates,
  wireMergedTickets,
  wireOutcomes,
  wireOverview,
  wireQueue,
  wireQuestions,
  wireReviewEffort,
  wireRun,
  wireSchedule,
  wireSlo,
  wireTicket,
  wireTickets,
  wireTokens,
  wireTrace,
} from "../browser/wire";
import { createClient, type Client } from "./api";
import * as shapes from "./shapes";
import { ticketState } from "./ticketstate";

// What the control plane really sends, kept by its own test in `contract/` (the Elixir test
// `ControlPlane.Api.ContractTest`), read here with the client's own parsers. The rest of this suite
// writes the answers it expects from the fixtures, so it can only agree with itself; these files are
// the control plane's, so a field the control plane renames or drops, or a type it changes, fails
// here and not on a page.

const directory = join(__dirname, "contract");
const kept = (name: string): unknown => JSON.parse(readFileSync(join(directory, `${name}.json`), "utf8"));

const repository = "erinversfeldcodes/gazebolang";
const implementation = "00000000-0000-4000-8000-000000000001";
const review = "00000000-0000-4000-8000-000000000002";

/** A fetch that answers each address with the file kept for it, and a write with the token it was given. */
function control(files: Readonly<Record<string, string>>): typeof fetch {
  return async (input, init) => {
    const path = new URL(String(input), "http://control.test").pathname;
    if (init?.method === "POST") return new Response("{}", { status: 200 });
    const name = files[path];
    if (name === undefined) return new Response(JSON.stringify({ error: `no file is kept for ${path}` }), { status: 404 });
    return new Response(JSON.stringify(kept(name)), { status: 200 });
  };
}

const files: Readonly<Record<string, string>> = {
  "/api/session": "session",
  "/api/tickets": "tickets",
  [`/api/tickets/${repository}/12`]: "ticket",
  "/api/queue": "queue",
  [`/api/tickets/${repository}/12/findings`]: "findings",
  "/api/labels/queue": "label_queue",
  "/api/calibration": "calibration",
  "/api/schedule": "schedule",
  "/api/slo": "slo",
  "/api/alerts": "alerts",
  [`/api/tickets/${repository}/12/trace`]: "trace",
  [`/api/tickets/${repository}/12/attempts/diff`]: "attempt_diff",
  "/api/fleet": "fleet",
  [`/api/workloads/${implementation}`]: "run",
  "/api/spend/days": "spend_days",
  "/api/spend/overview": "spend_overview",
  "/api/spend/merged": "spend_merged",
  "/api/outcomes": "outcomes",
  "/api/questions": "questions",
  [`/api/workloads/${implementation}/account`]: "account",
  [`/api/workloads/${implementation}/gates`]: "gates",
  [`/api/tickets/${repository}/12/verdicts`]: "verdicts",
  [`/api/tickets/${repository}/12/review-effort`]: "review_effort",
  "/api/device-tokens": "device_tokens",
  "/api/csrf": "csrf",
};

const client: Client = createClient(control(files));

/** A queue the client read, written back under the control plane's names. */
const wireLabelQueueOf = (queue: Awaited<ReturnType<Client["labelQueue"]>>) => shapes.labelQueue.write(queue);

/** Each file, the read of the client that parses it, and what must have come through that read from the seeded data. */
const reads: readonly (readonly [string, () => Promise<unknown>, (value: any) => void])[] = [
  ["session", () => client.session(), (v) => expect(v.login).toBe("octocat")],
  [
    "tickets",
    () => client.tickets(),
    (v) => {
      expect(v.map((t: { number: number }) => t.number)).toContain(12);
      // A pull request settle handed to a person is on the board as something that needs them, and is not read as shipped.
      const handed = v.find((t: { number: number }) => t.number === 42);
      expect(handed.needs).toEqual({ kind: "hand_over", text: "No revision was made for it.", checks: ["preview"], answer: null });
      expect(ticketState(handed)).toBe("needs you");
      // A ticket waiting for a worker whose only worker refuses for want of disk is stalled, with the figures, and is not read as merely waiting.
      const stalled = v.filter((t: { stalled: unknown }) => t.stalled !== null);
      expect(stalled.length).toBeGreaterThan(0);
      expect(stalled[0].stalled.waitingFor).toBe("disk");
      expect(stalled[0].stalled.text).toBe("no worker is claiming: free disk is 4.1 GB, the floor is 5 GB");
      expect(ticketState(stalled[0])).toBe("stalled");
    },
  ],
  [
    "ticket",
    () => client.ticket(repository, 12),
    (v) => {
      expect(v.workloads.length).toBeGreaterThan(0);
      // What the agent proposed from this ticket reached the page's shape, with the label it asked for.
      expect(v.followUps).toEqual([
        { title: "The retry loop spins on an empty token", number: 501, url: `https://github.com/${repository}/issues/501`, askedFor: ["heph:ready"] },
      ]);
    },
  ],
  ["queue", () => client.queue(), (v) => expect(v[0].id).toBe("00000000-0000-4000-8000-000000000004")],
  ["findings", () => client.findings(repository, 12), (v) => expect(Array.isArray(v)).toBe(true)],
  [
    "label_queue",
    () => client.labelQueue(null),
    (v) => {
      // The seed offers things to label, so the queue holds one and the labelling page has something to show.
      expect(v.item).not.toBeNull();
      expect(v.item.kind).toBe("requirement_verdict");
      expect(v.labelled).toBe(0);
      expect(v.remaining).toBe(2);
    },
  ],
  ["calibration", () => client.calibration(null), (v) => expect(v).toBeDefined()],
  ["schedule", () => client.schedule(), (v) => expect(typeof v.limit).toBe("number")],
  ["slo", () => client.slo(null), (v) => expect(v.indicators.length).toBeGreaterThan(0)],
  ["alerts", () => client.alerts(), (v) => expect(Array.isArray(v)).toBe(true)],
  ["trace", () => client.trace(repository, 12), (v) => expect(v.diagnosis).toBeDefined()],
  ["attempt_diff", () => client.attemptDiff(repository, 12, implementation, review), (v) => expect(v.a.id).toBe(implementation)],
  ["fleet", () => client.fleet(null), (v) => expect(v).toBeDefined()],
  [
    "run",
    () => client.workload(implementation),
    (v) => {
      expect(v.id).toBe(implementation);
      // The session the control plane really sends is read by the dashboard's own parser.
      expect(v.agent.runtime).toBe("claude_code");
      expect(v.agent.sessionId).toMatch(/^[0-9a-f-]{36}$/);
      expect(v.agent.container).toBe("heph-4242-3");
      // The sitting the control plane really sends is read by the dashboard's own parser, as a person's.
      expect(v.interactiveSessions).toHaveLength(1);
      expect(v.interactiveSessions[0]).toMatchObject({ osUser: "erin", githubLogin: "erinversfeldcodes", seconds: 450, turnsBy: "person" });
    },
  ],
  ["spend_days", () => client.spendDays(repository, 14), (v) => expect(Array.isArray(v)).toBe(true)],
  ["spend_overview", () => client.spendOverview(28), (v) => expect(Array.isArray(v.days)).toBe(true)],
  [
    "spend_merged",
    () => client.mergedTickets(14),
    (v) => {
      expect(v).not.toBeNull();
      expect(v.merged).toBeGreaterThan(0);
      expect(v.usd?.median).toBeGreaterThan(0);
    },
  ],
  ["outcomes", () => client.outcomes("skill", 28, { changeSize: null, ticketSize: null }), (v) => expect(v.group).toBe("skill")],
  ["questions", () => client.questions(), (v) => expect(v[0].question).toMatch(/database/)],
  ["account", () => client.agentText(implementation), (v) => expect(v.account).toMatch(/parser/)],
  ["gates", () => client.gates(implementation), (v) => expect(v[0].name).toBe("format")],
  ["verdicts", () => client.verdicts(repository, 12), (v) => expect(v.length).toBe(2)],
  ["review_effort", () => client.reviewEffort(repository, 12), (v) => expect(Array.isArray(v.lenses)).toBe(true)],
  ["device_tokens", () => client.deviceTokens(), (v) => {
      expect(v.map((t: { name: string }) => t.name)).toContain("laptop");
      // A worker that said it refuses claims is read with its figures; one with room is read as not refusing.
      expect(v.find((t: { name: string }) => t.name === "spare").disk).toMatchObject({ refusing: true, freeBytes: 3_000_000_000, floorBytes: 5_000_000_000 });
      expect(v.find((t: { name: string }) => t.name === "laptop").disk).toMatchObject({ refusing: false, freeBytes: 90_000_000_000 });
      // The last cleanup each worker reported is read as the control plane kept it, a cleanup that freed nothing included.
      expect(v.find((t: { name: string }) => t.name === "laptop").cleanup).toMatchObject({ removed: 3, freedBytes: 2_000_000_000 });
      expect(v.find((t: { name: string }) => t.name === "spare").cleanup).toMatchObject({ removed: 0, freedBytes: 0 });
    }],
];

/** A client whose every write is answered as the control plane answered it, with the status it gave, after the token it gave for the session. */
function answeredAs(name: string): Client {
  const { status, body } = kept(name) as { status: number; body: unknown };
  return createClient(async (_input, init) =>
    init?.method === "POST" ? new Response(JSON.stringify(body), { status }) : new Response(JSON.stringify(kept("csrf")), { status: 200 }),
  );
}

const done = { ok: true, value: null } as const;
const refused = (error: string) => ({ ok: false, error }) as const;

/** Each write the dashboard makes, the file kept of what the control plane answered it, and what the dashboard makes of that answer. */
const writes: readonly (readonly [string, (client: Client) => Promise<unknown>, unknown])[] = [
  ["write_label", (c) => c.label("finding", "w-1:abc", "pass"), done],
  ["write_label_not_on_offer", (c) => c.label("finding", "nothing", "pass"), refused("not found")],
  ["write_label_bad_call", (c) => c.label("finding", "nothing", "pass"), refused("a call is pass or fail")],
  ["write_mark", (c) => c.markFinding(implementation, "key", true), done],
  ["write_mark_unmarked", (c) => c.markFinding(implementation, "key", false), done],
  ["write_mark_unknown", (c) => c.markFinding(implementation, "nothing", true), refused("not found")],
  ["write_move", (c) => c.move(implementation, { kind: "top" }), done],
  ["write_move_bad", (c) => c.move(implementation, { kind: "up", by: 1 }), refused("that is not a move")],
  ["write_cancel_queued", (c) => c.cancel(implementation), { ok: true, value: { state: "cancelled" } }],
  // A run an executor holds is asked to stop, and the control plane says so with 202.
  ["write_cancel_held", (c) => c.cancel(review), { ok: true, value: { state: "cancelling" } }],
  ["write_cancel_ended", (c) => c.cancel(implementation), refused("the workload has ended already")],
  ["write_reply", (c) => c.reply(repository, 20, "Postgres."), { commented: true, approved: true, error: null }],
  ["write_reply_not_waiting", (c) => c.reply(repository, 99, "Postgres."), { commented: false, approved: false, error: "no question is waiting on this ticket" }],
  [
    "write_reply_unsupported",
    (c) => c.reply(repository, 20, "Postgres."),
    { commented: false, approved: false, error: "this repository's tracker cannot take a reply as you; nothing was sent" },
  ],
  [
    "write_reply_signed_in_again",
    (c) => c.reply(repository, 20, "Postgres."),
    { commented: false, approved: false, error: "sign in again to reply: this session cannot act as you" },
  ],
  ["write_hand_over", (c) => c.answerHandOver(repository, 42, "confirm", "Right."), { answered: true, error: null }],
  [
    "write_hand_over_not_handed",
    (c) => c.answerHandOver(repository, 99, "confirm", "Right."),
    { answered: false, error: "nothing was handed over on this ticket" },
  ],
  [
    "write_device_token",
    (c) => c.makeDeviceToken("desktop"),
    {
      ok: true,
      value: {
        secret: "a-device-token-given-once",
        token: { id: "00000000-0000-4000-8000-0000000000ff", name: "desktop", createdAt: "2026-01-01T00:00:00Z", lastSeenAt: null, revokedAt: null, connected: false, running: 0, slots: 1, disk: null, cleanup: null },
      },
    },
  ],
  ["write_device_token_revoke", (c) => c.revokeDeviceToken("t-1"), done],
  ["write_device_token_revoke_unknown", (c) => c.revokeDeviceToken("t-1"), refused("not found")],
];

describe("what the control plane really sends, read by the dashboard's own parsers", () => {
  it.each(reads)("reads the kept %s", async (_name, read, check) => {
    check(await read());
  });

  it.each(writes)("makes of the answer the control plane kept for the write %s what the page needs", async (name, write, expected) => {
    expect(await write(answeredAs(name))).toEqual(expected);
  });

  // The browser tests are answered by the stand-in, which writes the client's values under the names the
  // descriptions in `shapes.ts` give them. Written back from what the control plane really sent, they are
  // what it sent, so the names the stand-in uses are the control plane's.
  const written: readonly (readonly [string, () => Promise<unknown>])[] = [
    ["tickets", async () => wireTickets(await client.tickets())],
    ["ticket", async () => wireTicket((await client.ticket(repository, 12))!)],
    ["run", async () => wireRun((await client.workload(implementation))!)],
    ["queue", async () => wireQueue(await client.queue())],
    ["findings", async () => wireFindings(await client.findings(repository, 12))],
    ["schedule", async () => wireSchedule(await client.schedule())],
    ["slo", async () => wireSlo(await client.slo(null))],
    ["alerts", async () => wireAlerts(await client.alerts())],
    ["trace", async () => wireTrace(await client.trace(repository, 12))],
    ["attempt_diff", async () => wireAttemptDiff(await client.attemptDiff(repository, 12, implementation, review))],
    ["fleet", async () => wireFleet(await client.fleet(null))],
    ["calibration", async () => wireCalibration(await client.calibration(null))],
    ["spend_days", async () => wireDays(await client.spendDays(repository, 14))],
    ["spend_overview", async () => wireOverview(await client.spendOverview(28))],
    ["spend_merged", async () => wireMergedTickets(await client.mergedTickets(14))],
    ["outcomes", async () => wireOutcomes(await client.outcomes("skill", 28, { changeSize: null, ticketSize: null }))],
    ["questions", async () => wireQuestions(await client.questions())],
    ["gates", async () => wireGates(await client.gates(implementation))],
    ["label_queue", async () => wireLabelQueueOf(await client.labelQueue(null))],
    ["review_effort", async () => wireReviewEffort(await client.reviewEffort(repository, 12))],
    ["device_tokens", async () => wireTokens(await client.deviceTokens())],
  ];

  it.each(written)("writes what the control plane sent as %s under the names the control plane used", async (name, write) => {
    expect(kept(name)).toMatchObject(JSON.parse(JSON.stringify(await write())));
  });

  // What the queue offers once a label was written: one more labelled, one fewer remaining, and the next thing.
  it("reads the queue the control plane kept after a label was written, and shows the label in its counts", async () => {
    const after = await createClient(async () => new Response(JSON.stringify(kept("label_queue_after_label")), { status: 200 })).labelQueue(null);
    const before = await client.labelQueue(null);
    expect(after.labelled).toBe(before.labelled + 1);
    expect(after.remaining).toBe(before.remaining - 1);
    expect(after.item).not.toBeNull();
    expect(after.item?.id).not.toBe(before.item?.id);
    expect(kept("label_queue_after_label")).toMatchObject(JSON.parse(JSON.stringify(wireLabelQueueOf(after))));
  });

  it("reads the token the control plane gave for a write, and sends the write with it", async () => {
    const sent: { path: string; token: string | null }[] = [];
    const fetcher: typeof fetch = async (input, init) => {
      const path = new URL(String(input), "http://control.test").pathname;
      if (init?.method === "POST") {
        sent.push({ path, token: new Headers(init.headers).get("x-csrf-token") });
        return new Response("{}", { status: 200 });
      }
      return new Response(JSON.stringify(kept("csrf")), { status: 200 });
    };
    const result = await createClient(fetcher).label("finding", "w-1:abc", "pass");
    expect(result.ok).toBe(true);
    expect(sent).toEqual([{ path: "/api/labels", token: "a-signed-token" }]);
  });

  it("keeps a file for every read and every write, and reads every file that is kept", () => {
    const onDisk = readdirSync(directory)
      .filter((file) => file.endsWith(".json"))
      .map((file) => file.slice(0, -".json".length))
      .sort();
    const read = [...reads.map(([name]) => name), ...writes.map(([name]) => name), "csrf", "label_queue_after_label"].sort();
    expect(onDisk).toEqual(read);
  });

  it("refuses a file in which a field has the wrong type, so that a parser that read anything would be seen", async () => {
    const broken = createClient(async () => {
      const ticket = kept("ticket") as { number: unknown };
      return new Response(JSON.stringify({ ...ticket, number: "twelve" }), { status: 200 });
    });
    await expect(broken.ticket(repository, 12)).rejects.toThrow();
  });
});
