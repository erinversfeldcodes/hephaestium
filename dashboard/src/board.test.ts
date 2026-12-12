import { describe, expect, it } from "vitest";
import type { TicketSummary } from "./api";
import { elapsedWords, grouped, groupOf, lastEvent, needsText, openWords, type GroupId } from "./board";
import { summary } from "./fixtures";

const now = new Date("2026-11-24T12:00:00Z");
const minutesAgo = (n: number) => new Date(now.getTime() - n * 60_000).toISOString();

function ticket(over: Partial<TicketSummary> = {}, state = "running", at = minutesAgo(10)): TicketSummary {
  return { ...summary, ...over, latest: { id: "w", kind: "implementation", state, at } };
}
const pull = (state: "open" | "merged" | "closed") => ({ number: 7, url: "https://example.test/7", state, checks: "none" as const });
const failed = ticket({ needs: { kind: "failure", step: "format-rust", runs: 3, reason: null } }, "failed");
const asking = ticket({ needs: { kind: "question", text: "Which database should the guards be stored in?" } }, "blocked");

describe("a ticket whose run was cancelled", () => {
  const cancelled = ticket({ needs: { kind: "cancelled" } }, "cancelled");

  it("is in Needs you and not in flight", () => {
    expect(groupOf(cancelled, now)).toBe("needs");
  });

  it("says that nothing is queued and what a person can do", () => {
    expect(needsText({ kind: "cancelled" }, 2)).toBe("Cancelled: nothing is queued. Run it again, or close it.");
    expect(lastEvent(cancelled, now)).toMatch(/^cancelled /);
  });
});

describe("a ticket whose pull request was handed to a person", () => {
  const handed = ticket(
    { settledAt: "2026-11-24T11:00:00Z", pullRequest: pull("open"), needs: { kind: "hand_over", text: "It was not revised.", checks: ["preview", "audit"], answer: null } },
    "completed",
  );

  it("is in Needs you, and not among what shipped", () => {
    expect(groupOf(handed, now)).toBe("needs");
  });

  it("says which checks were handed over and what to do, and when", () => {
    expect(needsText(handed.needs!, 1)).toBe("Handed over: preview, audit were not revised. Confirm the explanation, or say it is wrong.");
    expect(lastEvent(handed, now)).toMatch(/^handed over /);
  });

  it("says who answered, once someone has", () => {
    const answered = { kind: "hand_over" as const, text: "t", checks: ["preview"], answer: { answer: "confirm" as const, reason: null, by: "octocat", at: "2026-11-24T11:30:00Z" } };
    expect(needsText(answered, 1)).toBe("Handed over: preview was not revised. octocat confirmed the explanation; the pull request is yours to act on.");
  });
});

describe("which group a ticket is in", () => {
  it("puts a ticket with a question, or a failure nothing has restarted, in Needs you", () => {
    expect(groupOf(asking, now)).toBe("needs");
    expect(groupOf(failed, now)).toBe("needs");
  });

  it("puts a ticket that is queued, running, in review or in CI in In flight", () => {
    expect(groupOf(ticket({}, "queued"), now)).toBe("flight");
    expect(groupOf(ticket({}, "running"), now)).toBe("flight");
    expect(groupOf(ticket({ pullRequest: pull("open") }, "completed"), now)).toBe("flight");
    expect(groupOf({ ...summary, latest: null, workloads: 0 }, now)).toBe("flight");
  });

  it("puts a merged ticket and one that settled this week in Shipped this week", () => {
    expect(groupOf(ticket({ pullRequest: pull("merged") }, "completed"), now)).toBe("shipped");
    expect(groupOf(ticket({ settledAt: minutesAgo(60) }, "completed"), now)).toBe("shipped");
  });

  it("puts a ticket whose pull request was closed without merging in Abandoned this week, and not for longer than a week", () => {
    expect(groupOf(ticket({ pullRequest: pull("closed") }, "completed"), now)).toBe("abandoned");
    const old = minutesAgo(8 * 24 * 60);
    expect(groupOf(ticket({ pullRequest: pull("closed") }, "completed", old), now)).toBeNull();
  });

  it("puts a shipped ticket whose last run failed in Shipped this week, not under what failed", () => {
    expect(groupOf(ticket({ pullRequest: pull("merged") }, "failed"), now)).toBe("shipped");
  });

  it("leaves off the board a ticket that settled more than a week ago, but not a merged one still to be judged", () => {
    const old = minutesAgo(8 * 24 * 60);
    expect(groupOf(ticket({ settledAt: old }, "completed", old), now)).toBeNull();
    expect(groupOf(ticket({ pullRequest: pull("merged") }, "completed", old), now)).toBe("shipped");
  });
});

describe("the groups", () => {
  it("are in the order Needs you, In flight, Shipped this week, with the most recently changed first, and none that is empty", () => {
    const rows = [
      ticket({ number: 1, title: "old flight" }, "running", minutesAgo(300)),
      ticket({ number: 2, title: "new flight" }, "running", minutesAgo(5)),
      { ...failed, number: 3 },
    ];
    const result = grouped(rows, now);

    expect(result.map((g) => g.title)).toEqual(["Needs you", "In flight"]);
    expect(result[1]!.tickets.map((t) => t.number)).toEqual([2, 1]);
  });

  // A check is trusted once it is seen to fail on a planted violation.
  const failedTicketIsUnderNeedsYou = (place: (t: TicketSummary) => GroupId | null) => place(failed) === "needs";

  it("fails the check that a failed ticket is under Needs you when it is planted elsewhere", () => {
    expect(failedTicketIsUnderNeedsYou((t) => groupOf(t, now))).toBe(true);
    expect(failedTicketIsUnderNeedsYou(() => "flight")).toBe(false);
  });
});

describe("a ticket in words", () => {
  it("says a question and a failure as the ticket asks", () => {
    expect(needsText(asking.needs!, 1)).toBe("Asks: “Which database should the guards be stored in?”");
    expect(needsText(failed.needs!, 3)).toBe("Failed: format-rust on all 3 runs. Fix it, or run it again.");
    expect(needsText({ kind: "failure", step: "test", runs: 2, reason: null }, 5)).toBe("Failed: test on the last 2 runs. Fix it, or run it again.");
    expect(needsText({ kind: "failure", step: "test", runs: 1, reason: null }, 1)).toBe("Failed: test on its only run. Fix it, or run it again.");
    expect(needsText({ kind: "failure", step: "test", runs: 1, reason: null }, 4)).toBe("Failed: test on the last run. Fix it, or run it again.");
  });

  it("gives a short account of the last event", () => {
    expect(lastEvent(ticket({}, "running", minutesAgo(12)), now)).toBe("started 12 min ago");
    expect(lastEvent(ticket({}, "queued", minutesAgo(5)), now)).toBe("approved 5 min ago");
    expect(lastEvent({ ...failed, latest: { ...failed.latest!, at: minutesAgo(120) } }, now)).toBe("failed 2 h ago after 3 runs");
    expect(lastEvent(ticket({ settledAt: minutesAgo(60) }, "completed", minutesAgo(90)), now)).toBe("closed 1 h ago");
  });
});

describe("a ticket that was judged and left open", () => {
  const judged = ticket({ needs: { kind: "verdict", verdict: "owed", holding: [] } }, "completed");

  it("says when it was judged", () => {
    expect(lastEvent(judged, now)).toBe("judged 10 min ago");
  });

  it("says the verdict in words, and what holds it open", () => {
    expect(needsText({ kind: "verdict", verdict: "cannot_judge", holding: ["owed: a day of soak"] }, 1)).toBe(
      "Could not be judged. A person decides whether it closes. It stays open: owed: a day of soak.",
    );
    expect(needsText({ kind: "verdict", verdict: "not_met", holding: [] }, 1)).toBe("Judged: not met. A person decides whether it closes.");
  });
});

describe("the count against the limit", () => {
  it.each([
    [{ open: 0, limit: 2, inFlight: 0, needsYou: 0 }, "Open 0/2 (0 in flight, 0 need you)"],
    [{ open: 1, limit: 2, inFlight: 0, needsYou: 1 }, "Open 1/2 (0 in flight, 1 needs you)"],
    [{ open: 3, limit: 3, inFlight: 1, needsYou: 2 }, "Open 3/3 (1 in flight, 2 need you)"],
  ])("is said for %j", (schedule, words) => {
    expect(openWords(schedule)).toBe(words);
  });
});

describe("how long a ticket has been going", () => {
  const approved = (minutesAgoApproved: number | null, over: Partial<TicketSummary> = {}) =>
    ticket({ approvedAt: minutesAgoApproved === null ? null : minutesAgo(minutesAgoApproved), ...over });

  it("is said for a ticket in flight, counted from its approval", () => {
    expect(elapsedWords(approved(90), now)).toBe("1 h 30 m elapsed");
    expect(elapsedWords(approved(12), now)).toBe("12 min elapsed");
  });

  it("is left out when the control plane does not hold when it was approved, or the time is in the future", () => {
    expect(elapsedWords(approved(null), now)).toBeNull();
    expect(elapsedWords(approved(-30), now)).toBeNull();
  });

  it("is left out for a ticket that is not in flight: one that asks something of a person, one that shipped, one abandoned", () => {
    expect(elapsedWords(approved(90, { needs: { kind: "question", text: "Which?" } }), now)).toBeNull();
    expect(elapsedWords(approved(90, { pullRequest: pull("merged") }), now)).toBeNull();
    expect(elapsedWords(approved(90, { pullRequest: pull("closed") }), now)).toBeNull();
  });

  it("says when a ticket merged, from the time the control plane holds, and not from its last run", () => {
    const merged = ticket({ pullRequest: pull("merged"), mergedAt: minutesAgo(125) }, "completed", minutesAgo(10));
    expect(lastEvent(merged, now)).toBe("merged 2 h ago");
    expect(lastEvent({ ...merged, mergedAt: null }, now)).toBe("merged, last run 10 min ago");
  });
});
