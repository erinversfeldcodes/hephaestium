import { describe, expect, it } from "vitest";
import { createClient, type TicketSummary, type TrackRun } from "./api";
import { summary } from "./fixtures";
import { ticketState, ticketStates, type TicketState } from "./ticketstate";

const run = (kind: string, state: string, over: Partial<TrackRun> = {}): TrackRun => ({
  kind,
  state,
  lens: null,
  at: "2026-11-20T09:00:00Z",
  failedGate: null,
  verdict: null,
  ...over,
});
const pull = (state: "open" | "merged" | "closed", checks: "passing" | "failing" | "pending" | "none" = "passing") => ({
  number: 7,
  url: "https://example.test/7",
  state,
  checks,
});

function ticket(runs: readonly TrackRun[], over: Partial<TicketSummary> = {}): TicketSummary {
  const last = runs.at(-1);
  return {
    ...summary,
    runs,
    workloads: runs.length,
    latest: last === undefined ? null : { id: "w", state: last.state, kind: last.kind, at: last.at },
    needs: null,
    waiting: null,
    pullRequest: null,
    ...over,
  };
}

// A ticket that shipped, whose last run failed: its judging could not be made.
const shippedButLastRunFailed = ticket([run("implementation", "completed"), run("completeness", "failed")], { pullRequest: pull("merged") });
// A ticket with its reviews queued: the control plane marks it waiting, since the latest run is queued.
const reviewsQueued = ticket([run("implementation", "completed"), run("review", "queued", { lens: "spec" }), run("review", "queued", { lens: "security" })], {
  pullRequest: pull("open", "pending"),
  waiting: { since: "2026-11-20T09:05:00Z", approvedBy: "octocat", noWorker: false },
});

/** The rule under test, as a check that any way of reading a state can be held to. */
const readsTheTrack = (stateOf: (t: TicketSummary) => string) =>
  stateOf(shippedButLastRunFailed) === "shipped" && stateOf(reviewsQueued) === "in flight";

describe("a ticket's state comes from its track", () => {
  it("reads shipped for a shipped ticket whose last run failed", () => {
    expect(shippedButLastRunFailed.latest?.state).toBe("failed");
    expect(ticketState(shippedButLastRunFailed)).toBe("shipped");
  });

  it("reads in flight for a ticket with reviews queued, though its latest run is queued", () => {
    expect(reviewsQueued.latest?.state).toBe("queued");
    expect(ticketState(reviewsQueued)).toBe("in flight");
  });

  it("fails the check when the state is read from the latest run, which is the planted violation", () => {
    expect(readsTheTrack(ticketState)).toBe(true);
    expect(readsTheTrack((t) => t.latest?.state ?? "waiting")).toBe(false);
  });

  it("reads waiting for a ticket with no run, or whose implementation waits for a worker", () => {
    expect(ticketState(ticket([], { waiting: { since: null, approvedBy: "octocat", noWorker: true } }))).toBe("waiting");
    expect(ticketState(ticket([run("implementation", "queued")]))).toBe("waiting");
  });

  it("reads in flight while an agent works, and while its pull request waits on checks", () => {
    expect(ticketState(ticket([run("implementation", "running")]))).toBe("in flight");
    expect(ticketState(ticket([run("implementation", "completed")], { pullRequest: pull("open", "pending") }))).toBe("in flight");
  });

  it("reads needs you for a ticket that asks a person for something", () => {
    expect(ticketState(ticket([run("implementation", "failed")], { needs: { kind: "failure", step: "format-rust", runs: 1, reason: null } }))).toBe("needs you");
    expect(ticketState(ticket([run("implementation", "blocked")], { needs: { kind: "question", text: "Which?" } }))).toBe("needs you");
  });

  it("reads shipped for a merged ticket and for one judged and closed", () => {
    expect(ticketState(ticket([run("implementation", "completed")], { pullRequest: pull("merged") }))).toBe("shipped");
    expect(ticketState(ticket([run("implementation", "completed")], { settledAt: "2026-11-21T09:00:00Z" }))).toBe("shipped");
  });

  it("reads needs you, never shipped, for a settled ticket whose open pull request was handed to a person", async () => {
    // As the control plane sends it: the run is settled, so the ticket is closed as far as its runs go, and its pull request is open.
    const wire = {
      repository: "o/r",
      number: 3,
      title: "T",
      workloads: 1,
      settled_at: "2026-12-12T09:00:00Z",
      latest: { id: "w", state: "completed", kind: "implementation", at: "2026-12-12T08:00:00Z" },
      waiting: null,
      pull_request: { number: 7, url: "https://example.test/7", state: "open", checks: "failing" },
      runs: [{ kind: "implementation", state: "completed", lens: null, at: "2026-12-12T08:00:00Z", failed_gate: null, verdict: null }],
      spend_usd: 0,
      needs: { kind: "hand_over", text: "It was not revised.", checks: ["preview"], answer: null },
    };
    const [handed] = await createClient(async () => new Response(JSON.stringify({ tickets: [wire] }), { status: 200 })).tickets();

    expect(handed?.settledAt).not.toBeNull();
    expect(ticketState(handed!)).toBe("needs you");
    // Without what it needs, the same row is what shipped means, which is how it used to be read.
    expect(ticketState({ ...handed!, needs: null })).toBe("shipped");
  });

  it("reads needs you for a hand-over that a person confirmed, because the pull request is still theirs to act on", () => {
    const confirmed = { kind: "hand_over" as const, text: "t", checks: ["preview"], answer: { answer: "confirm" as const, reason: null, by: "octocat", at: "2026-12-12T09:00:00Z" } };
    expect(ticketState(ticket([run("implementation", "completed")], { settledAt: "2026-12-12T09:00:00Z", pullRequest: pull("open", "failing"), needs: confirmed }))).toBe("needs you");
  });

  it("reads abandoned for a ticket whose pull request was closed without merging, whatever else it asks", () => {
    expect(ticketState(ticket([run("implementation", "failed")], { pullRequest: pull("closed", "failing") }))).toBe("abandoned");
    expect(
      ticketState(ticket([run("implementation", "completed")], { pullRequest: pull("closed"), needs: { kind: "cancelled" } })),
    ).toBe("abandoned");
  });

  it("has these six words and no other", () => {
    const seen = new Set<TicketState>([
      ticketState(ticket([])),
      ticketState(reviewsQueued),
      ticketState(ticket([run("implementation", "failed")], { needs: { kind: "cancelled" } })),
      ticketState(shippedButLastRunFailed),
      ticketState(ticket([], { pullRequest: pull("closed") })),
      ticketState(ticket([run("implementation", "queued")], { stalled: { since: "2026-11-20T09:00:00Z", waitingFor: "worker", text: "waiting for a worker to claim it" } })),
    ]);
    expect([...seen].sort()).toEqual([...ticketStates].sort());
  });
});
