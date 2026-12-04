import { describe, expect, it } from "vitest";
import type { TicketSummary, TrackRun } from "./api";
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

  it("reads abandoned for a ticket whose pull request was closed without merging, whatever else it asks", () => {
    expect(ticketState(ticket([run("implementation", "failed")], { pullRequest: pull("closed", "failing") }))).toBe("abandoned");
    expect(
      ticketState(ticket([run("implementation", "completed")], { pullRequest: pull("closed"), needs: { kind: "cancelled" } })),
    ).toBe("abandoned");
  });

  it("has these five words and no other", () => {
    const seen = new Set<TicketState>([
      ticketState(ticket([])),
      ticketState(reviewsQueued),
      ticketState(ticket([run("implementation", "failed")], { needs: { kind: "cancelled" } })),
      ticketState(shippedButLastRunFailed),
      ticketState(ticket([], { pullRequest: pull("closed") })),
    ]);
    expect([...seen].sort()).toEqual([...ticketStates].sort());
  });
});
