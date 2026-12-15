// Stands in for the control plane: every request the dashboard makes is answered here from the
// fixtures, so no control plane, database or login is needed. A request nothing here answers is
// recorded, and a test fails on it, so a page cannot quietly show an error where data belongs.
import type { Page, Request, Route } from "@playwright/test";
import type { DeviceToken, Finding, QueueEntry } from "../src/api";
import { gates, outcomes, reviewEffort, runDetail, verdicts } from "../src/fixtures";
import {
  closedPullRequest,
  closedTicket,
  endedRun,
  queuedRun,
  eventStream,
  failedDetail,
  handedDetail,
  handedTicket,
  failedRunDetail,
  failedGates,
  failedRun,
  failedTicket,
  heldDetail,
  heldTicket,
  limitedDetail,
  limitedTicket,
  judgedTicket,
  judgedVerdicts,
  revisedDetail,
  revisedEffort,
  revisedGates,
  revisedPassedGates,
  revisedTicket,
  goneFinding,
  calibrationFixture,
  labelItems,
  wireCalibration,
  wireLabelQueue,
  takenRun,
  narrowedOutcomes,
  recentDays,
  recentOverview,
  recentMergedTickets,
  wireDays,
  wireGates,
  wireOutcomes,
  wireOverview,
  wireMergedTickets,
  wireQuestions,
  wireFindings,
  wireQueue,
  wireReviewEffort,
  wireRun,
  wireSchedule,
  wireSlo,
  wireAlerts,
  wireTrace,
  wireAttemptDiff,
  wireFleet,
  fleetFor,
  wireTicket,
  wireTickets,
  wireTokens,
  wireVerdicts,
  world,
  sloWorld,
  alertsWorld,
  traceWorld,
  attemptDiffWorld,
} from "./wire";

export interface Answers {
  /** The requests nothing answered, and the writes refused for a missing or stale token. */
  readonly unanswered: string[];
  /** Starts the world again from the fixtures, and refuses any write that carries a token from before. */
  reset(): void;
  /** From now on every request is refused as a person who is not signed in is. */
  signOut(): void;
  /** Resolves once nothing the page asked for is still being answered, and the page has had its turn to ask for more. */
  quiet(): Promise<void>;
}

const json = (body: unknown, status = 200) => ({
  status,
  contentType: "application/json",
  body: JSON.stringify(body),
});

/** Where the control plane puts a waiting run that a person moved: `{to}`, `{up}` or `{down}`, as the API takes it. */
function moved(order: readonly QueueEntry[], id: string, how: Record<string, unknown>): QueueEntry[] | null {
  const from = order.findIndex((entry) => entry.id === id);
  if (from === -1) return null;
  const rest = order.filter((entry) => entry.id !== id);
  const by = (n: unknown) => (typeof n === "number" ? n : 0);
  const to =
    how["to"] === "top" ? 0
    : how["to"] === "bottom" ? rest.length
    : "up" in how ? Math.max(from - by(how["up"]), 0)
    : "down" in how ? Math.min(from + by(how["down"]), rest.length)
    : null;
  if (to === null) return null;
  // A move pins the run in the place it was given.
  return [...rest.slice(0, to), { ...order[from]!, pinned: true }, ...rest.slice(to)];
}

/** What a write carried, as fields: a body that is not an object carries none, and the writes then refuse it as the control plane does. */
function sentBody(request: Request): Record<string, unknown> {
  const body: unknown = request.postDataJSON();
  return typeof body === "object" && body !== null ? (body as Record<string, unknown>) : {};
}

const stubPage = { status: 200, contentType: "text/html", body: "<!doctype html><title>elsewhere</title><p>elsewhere</p>" };

export async function answerFromFixtures(page: Page, origin: string): Promise<Answers> {
  const unanswered: string[] = [];
  let tokens: DeviceToken[] = [...world.tokens];
  let queue: QueueEntry[] = [...world.queue];
  // What a person said of each finding: a mark, or null once taken back. A finding not in here is as the fixtures hold it.
  let marks = new Map<string, Finding["wrong"]>();
  // How many of the things a judge said have been labelled; the queue offers the next.
  let labelled = 0;
  // The runs that were cancelled; a run that was is served as cancelled from then on.
  let cancelled = new Set<string>();
  // Which load of the world this is. A write carries the token it was given, which names the load, so a
  // write that was sent before a reset and lands after it is refused and not applied to the world that replaced it.
  let load = 0;
  let signedOut = false;
  // What the page has asked for and not yet had an answer to, counted from the page's side so that
  // a request the stand-in has not yet seen is counted too.
  const outstanding = new Set<Request>();
  page.on("request", (request) => outstanding.add(request));
  page.on("requestfinished", (request) => outstanding.delete(request));
  page.on("requestfailed", (request) => outstanding.delete(request));

  function reset() {
    load += 1;
    tokens = [...world.tokens];
    queue = [...world.queue];
    marks = new Map();
    labelled = 0;
    cancelled = new Set();
  }

  await page.route(/.*/, async (route: Route) => {
    const request = route.request();
    const url = new URL(request.url());

    // A link out of the dashboard, and the sign-in and sign-out pages, are pages of other
    // systems: they are not loaded, and are answered with a stub so that a link can be followed.
    if (url.origin !== origin || url.pathname.startsWith("/auth/")) {
      if (request.resourceType() === "document") return route.fulfill(stubPage);
      return route.abort();
    }
    if (!url.pathname.startsWith("/api/")) {
      return route.continue();
    }

    const parts = url.pathname.split("/").slice(2).map(decodeURIComponent);
    const post = request.method() === "POST";
    const [head, a, b, c, d] = parts;

    if (signedOut) return route.fulfill(json({ error: "sign in" }, 401));
    // A write is the signed-in person's own: the control plane refuses one without the token it gave out.
    if (post && request.headers()["x-csrf-token"] !== `csrf-${load}`) {
      unanswered.push(`refused ${request.method()} ${url.pathname}: the token is missing or from an earlier load`);
      return route.fulfill(json({ error: "the CSRF token is missing or not valid" }, 403));
    }

    if (head === "session") return route.fulfill(json({ login: "octocat" }));
    if (head === "queue") return route.fulfill(json(wireQueue(queue)));
    if (head === "workloads" && b === "move" && post) {
      // A run a worker has taken is no longer waiting, and the control plane says so as a refusal.
      if (a === takenRun) return route.fulfill(json({ error: "the run is not waiting" }, 409));
      const next = moved(queue, a ?? "", sentBody(request));
      if (next === null) return route.fulfill(json({ error: "that is not a move" }, 400));
      queue = next;
      return route.fulfill(json({ moved: true }));
    }
    if (head === "workloads" && b === "cancel" && post) {
      // A run an agent is working on is asked to stop; one that is still queued ends at once; one that has ended cannot be.
      // The run `endedRun` is shown as running, and the control plane answers that it ended after the page was read.
      if (a === queuedRun) {
        cancelled.add(queuedRun);
        return route.fulfill(json({ state: "cancelled" }, 200));
      }
      return a === "w-2" ? route.fulfill(json({ state: "cancelling" }, 202)) : route.fulfill(json({ error: "the workload has ended already" }, 409));
    }
    if (head === "findings" && a === "mark" && post) {
      const { key, wrong } = sentBody(request);
      if (typeof key !== "string" || typeof wrong !== "boolean") return route.fulfill(json({ error: "a mark names a workload and a finding, and says whether it is wrong" }, 400));
      if (key === goneFinding) return route.fulfill(json({ error: "that finding is not on any run of this ticket" }, 404));
      marks.set(key, wrong ? { by: "octocat", at: "2026-11-24T08:10:00Z" } : null);
      return route.fulfill(json({ marked: wrong }));
    }
    if (head === "slo") return route.fulfill(json(wireSlo({ ...sloWorld, windowDays: Number(url.searchParams.get("days") ?? sloWorld.windowDays) })));
    if (head === "alerts") return route.fulfill(json(wireAlerts(alertsWorld)));
    if (head === "fleet") return route.fulfill(json(wireFleet(fleetFor(Number(url.searchParams.get("slots") ?? "2")))));
    if (head === "labels" && a === "queue") return route.fulfill(json(wireLabelQueue(labelled)));
    if (head === "labels" && a === undefined && post) {
      // A label names the kind of thing, which one, and the call; a body without all three is not one.
      const { kind, id, call } = sentBody(request);
      if (typeof kind !== "string" || typeof id !== "string" || typeof call !== "string") {
        return route.fulfill(json({ error: "a label names a kind and a thing, and says pass or fail" }, 400));
      }
      if (call !== "pass" && call !== "fail") return route.fulfill(json({ error: "a call is pass or fail" }, 400));
      if (id !== labelItems[labelled]?.id || kind !== labelItems[labelled]?.kind) return route.fulfill(json({ error: "that is not on offer" }, 404));
      labelled += 1;
      return route.fulfill(json({ labelled: true }));
    }
    if (head === "calibration") return route.fulfill(json(wireCalibration(calibrationFixture)));
    if (head === "schedule") return route.fulfill(json(wireSchedule(world.schedule)));
    if (head === "csrf") return route.fulfill(json({ csrfToken: `csrf-${load}` }));
    if (head === "tickets" && parts.length === 1) return route.fulfill(json(wireTickets(world.tickets)));
    if (head === "tickets" && a && b && c !== undefined) {
      if (d === undefined) {
        const shown =
          Number(c) === closedTicket
            ? { ...world.detail, number: closedTicket, title: "A ticket whose pull request was closed", pullRequest: closedPullRequest }
            : Number(c) === handedTicket
              ? handedDetail
              : Number(c) === failedTicket
              ? failedDetail
              : Number(c) === revisedTicket
                ? revisedDetail
                : Number(c) === limitedTicket
                  ? limitedDetail
                  : Number(c) === heldTicket
                    ? heldDetail
                    : world.detail;
        return route.fulfill(json(wireTicket(shown)));
      }
      if (d === "trace") return route.fulfill(json(wireTrace(traceWorld)));
      if (d === "attempts" && parts[5] === "diff") {
        // Each side is the run asked for, so a comparison that was chosen shows what was chosen.
        const [first, second] = [url.searchParams.get("a") ?? "", url.searchParams.get("b") ?? ""];
        const kind = (id: string) => (id === "w-1" ? "implementation" : "review");
        const asked = {
          ...attemptDiffWorld,
          a: { ...attemptDiffWorld.a, id: first, kind: kind(first) },
          b: { ...attemptDiffWorld.b, id: second, kind: kind(second) },
        };
        return route.fulfill(json(wireAttemptDiff(asked)));
      }
      if (d === "verdicts") return route.fulfill(json(wireVerdicts(Number(c) === judgedTicket ? judgedVerdicts : verdicts)));
      if (d === "review-effort") return route.fulfill(json(wireReviewEffort(Number(c) === revisedTicket ? revisedEffort : reviewEffort)));
      if (d === "findings") {
        return route.fulfill(json(wireFindings(world.findings.map((f) => (marks.has(f.key) ? { ...f, wrong: marks.get(f.key) ?? null } : f)))));
      }
      if (d === "reply" && post) {
        // An answer to a hand-over says which it is; the control plane keeps it only for a ticket it handed over.
        const given = request.postDataJSON() as { hand_over?: string };
        if (given.hand_over !== undefined) {
          return Number(c) === handedTicket ? route.fulfill(json({ answered: true })) : route.fulfill(json({ error: "nothing was handed over on this ticket" }, 409));
        }
        return route.fulfill(json({ commented: true, approved: true }));
      }
    }
    if (head === "questions") return route.fulfill(json(wireQuestions(world.questions)));
    if (head === "outcomes") {
      const asked = url.searchParams;
      const group = (["skill", "lens", "release", "model"] as const).find((each) => each === asked.get("group")) ?? "skill";
      const change = (["small", "medium", "large", "unknown"] as const).find((each) => each === asked.get("change_size")) ?? null;
      const ticket = (["small", "medium", "large", "epic", "unknown"] as const).find((each) => each === asked.get("ticket_size")) ?? null;
      return route.fulfill(json(wireOutcomes(narrowedOutcomes(outcomes, group, change, ticket))));
    }
    if (head === "spend" && a === "overview") return route.fulfill(json(wireOverview(recentOverview(Number(url.searchParams.get("days") ?? "28")))));
    if (head === "spend" && a === "merged") return route.fulfill(json(wireMergedTickets(recentMergedTickets(Number(url.searchParams.get("days") ?? "14")))));
    if (head === "spend" && a === "days") return route.fulfill(json(wireDays(recentDays(Number(url.searchParams.get("days") ?? "14")))));
    // The ticket page asks for the gates of every one of its runs, so any run answers for them.
    if (head === "workloads" && a && b === "gates") return route.fulfill(json(wireGates(
            a === failedRun ? failedGates : a === "r-a" ? revisedGates : a === "r-b" || a === "r-e" ? revisedPassedGates : a?.startsWith("r-") ? [] : gates,
          )));
    if (head === "workloads" && (a === "w-2" || a === endedRun || a === failedRun || a === queuedRun)) {
      if (b === undefined) {
        const shown =
          a === endedRun ? { ...runDetail, id: endedRun, subagentsStarted: null, reached: null }
          : a === failedRun ? failedRunDetail
          : a === queuedRun ? { ...runDetail, id: queuedRun, state: cancelled.has(queuedRun) ? "cancelled" : "queued", startedAt: null }
          : runDetail;
        return route.fulfill(json(wireRun(shown)));
      }
      if (b === "account") return route.fulfill(json({ account: "Guards now parse.", question: null, diagnosis: null, findings: [] }));
      if (b === "events") return route.fulfill({ status: 200, contentType: "text/event-stream", body: eventStream() });
    }
    if (head === "device-tokens") {
      if (a === undefined && !post) return route.fulfill(json(wireTokens(tokens)));
      if (a === undefined && post) {
        const { name } = sentBody(request);
        if (typeof name !== "string") return route.fulfill(json({ error: "a name of one to 80 characters is needed" }, 400));
        const made: DeviceToken = {
          id: `t-${tokens.length + 1}`,
          name,
          createdAt: "2026-11-24T08:00:00Z",
          lastSeenAt: null,
          revokedAt: null,
          connected: false,
          running: 0,
          slots: 1,
          disk: null,
          cleanup: null,
        };
        tokens = [made, ...tokens];
        return route.fulfill(json({ ...made, token: "heph_secret_once" }, 201));
      }
      if (a !== undefined && b === "revoke" && post) {
        tokens = tokens.map((t) => (t.id === a ? { ...t, revokedAt: "2026-11-24T08:05:00Z" } : t));
        return route.fulfill(json({ revoked: true }));
      }
    }

    unanswered.push(`${request.method()} ${url.pathname}${url.search}`);
    return route.fulfill(json({ error: "no fixture answers this" }, 404));
  });

  // The browser's own idle: whatever the page had queued to do runs before this answers.
  const turn = () => page.evaluate(() => new Promise<void>((done) => setTimeout(done, 0)));

  return {
    unanswered,
    reset,
    signOut() {
      signedOut = true;
    },
    async quiet() {
      // A control that writes asks for a token and then sends what it was asked to, so nothing in flight is
      // not yet quiet: the page is given its turn, and is quiet only when it has asked for nothing more.
      // No time is waited for, so a slow machine takes longer and is never wrong.
      for (let calm = 0; calm < 2; ) {
        if (outstanding.size > 0) {
          calm = 0;
          await page.waitForTimeout(10);
          continue;
        }
        await turn();
        calm = outstanding.size === 0 ? calm + 1 : 0;
      }
    },
  };
}
