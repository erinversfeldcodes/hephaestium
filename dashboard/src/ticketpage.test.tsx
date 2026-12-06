import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { PullRequest, Run } from "./api";
import { detail, fakeClient, noSpend, unknownProvenance } from "./fixtures";
import { TicketDetailPage } from "./views/TicketDetailPage";

const T0 = Date.parse("2026-11-19T09:00:00Z");
const at = (minutes: number) => new Date(T0 + minutes * 60_000).toISOString();
const now = T0 + 5 * 3_600_000;
const pull = (state: PullRequest["state"], checks: PullRequest["checks"] = "passing"): PullRequest => ({
  number: 63,
  url: "https://github.com/o/r/pull/63",
  state,
  checks,
});
function run(id: string, kind: string, state: string, from: number, to: number | null): Run {
  return { id, kind, state, approvedBy: "octocat", createdAt: at(from), startedAt: at(from), finishedAt: to === null ? null : at(to), trigger: null, pushed: null, branch: null, failedGate: null, worker: null, did: null, spend: noSpend, provenance: unknownProvenance };
}

function page(overrides: Parameters<typeof fakeClient>[0] = {}) {
  render(<TicketDetailPage client={fakeClient(overrides)} repository="o/r" number={12} now={now} />);
}

describe("the ticket page's header", () => {
  it("names the repository, number, approver and age, and links the issue and the pull request with its checks", async () => {
    page({ ticket: async () => ({ ...detail, pullRequest: pull("open") }) });

    expect(await screen.findByRole("heading", { name: "Teach the parser about guards" })).toBeInTheDocument();
    expect(screen.getByText(/erinversfeldcodes\/gazebolang #12 · approved by octocat · 5 h ago/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /On GitHub/ })).toHaveAttribute("href", detail.url);
    const pr = screen.getByRole("link", { name: /PR #63 · checks passing/ });
    expect(pr).toHaveAttribute("href", "https://github.com/o/r/pull/63");
    expect(within(pr).getByRole("img")).toHaveAttribute("data-checks", "passing");
  });

  it.each(["merged", "closed"] as const)("says a %s pull request is that, whatever its last checks were", async (state) => {
    page({ ticket: async () => ({ ...detail, pullRequest: pull(state, "failing") }) });

    const pr = await screen.findByRole("link", { name: new RegExp(`PR #63 · ${state}`) });
    expect(pr).not.toHaveTextContent("checks");
    expect(within(pr).getByRole("img")).toHaveAccessibleName(`pull request ${state}`);
    // Checks of a pull request that is no longer open say nothing, so its dot carries none.
    expect(within(pr).getByRole("img")).not.toHaveAttribute("data-checks");
  });

  it("says where the ticket stands in the ticket's words, from the ticket and not from its last run", async () => {
    const failedLast = { ...detail, pullRequest: pull("merged"), workloads: [run("a", "implementation", "completed", 0, 30), run("b", "completeness", "failed", 31, 40)] };
    page({ ticket: async () => failedLast });
    await screen.findByRole("heading", { name: "Teach the parser about guards" });
    expect(document.querySelector(".sub .state")).toHaveTextContent("shipped");
  });

  it("says a ticket that asks something of a person needs them, from what the ticket says it needs", async () => {
    page({ ticket: async () => ({ ...detail, needs: { kind: "cancelled" } }) });
    await screen.findByRole("heading", { name: "Teach the parser about guards" });
    expect(document.querySelector(".sub .state")).toHaveTextContent("needs you");
  });

  it("says in where it is that the newest run failed at a gate, from the run", async () => {
    const stopped = { ...run("a", "implementation", "failed", 0, 30), failedGate: "format-rust" };
    page({ verdicts: async () => [], ticket: async () => ({ ...detail, workloads: [stopped] }) });
    const where = await screen.findByRole("region", { name: "Where it is" });
    expect(where).toHaveTextContent("Failed at gates, format-rust");
  });

  it("counts the ticket's age and its elapsed time from the approval the control plane served, not from the first run", async () => {
    const approved = new Date(T0 - 3 * 3_600_000).toISOString();
    page({ ticket: async () => ({ ...detail, approvedAt: approved, workloads: [run("a", "implementation", "completed", 0, 30)] }) });
    await screen.findByRole("heading", { name: "Teach the parser about guards" });
    // Approved 3 h before the run was made, and now is 5 h after the run was made.
    expect(screen.getByText(/approved by octocat · 8 h ago/)).toBeInTheDocument();
    const figures = screen.getByLabelText("Figures");
    // From the approval to the end of the last run: 3 h and 30 min.
    expect(within(within(figures).getByText("Elapsed").parentElement!).getByText(/3 h/)).toBeInTheDocument();
  });

  it("falls back to the first run's start when the approval is not held", async () => {
    page({ ticket: async () => ({ ...detail, approvedAt: null, workloads: [run("a", "implementation", "completed", 0, 30)] }) });
    await screen.findByRole("heading", { name: "Teach the parser about guards" });
    expect(screen.getByText(/approved by octocat · 5 h ago/)).toBeInTheDocument();
  });

  it("has no pull request link when there is no pull request", async () => {
    page();
    await screen.findByRole("link", { name: /On GitHub/ });
    expect(screen.queryByRole("link", { name: /PR #/ })).toBeNull();
  });
});

describe("the four figures", () => {
  it("shows spend, runs and how many run, review rounds with findings and fixes, and elapsed time", async () => {
    page();
    const figures = await screen.findByLabelText("Figures");
    const tile = (name: string) => within(figures).getByText(name).parentElement!;

    expect(tile("Spend")).toHaveTextContent("$1.5012,345 tokens");
    expect(tile("Runs")).toHaveTextContent("21 running");
    await within(tile("Review rounds")).findByText("2 findings, 1 fixed");
    expect(tile("Review rounds")).toHaveTextContent("4"); // 2 before the push, then the first review round and 1 revision
    expect(tile("Elapsed")).toHaveTextContent("5 h");
  });
});

describe("the runs panel", () => {
  const runs = [
    run("a", "implementation", "completed", 0, 40),
    run("b", "review", "failed", 41, 46),
    run("c", "revision", "running", 46, null),
  ];

  it("has a lane for each run, its colour for its state, and each ends in the run's own words", async () => {
    page({ ticket: async () => ({ ...detail, workloads: runs }) });
    const panel = await screen.findByRole("region", { name: "Runs" });
    const lanes = within(panel).getAllByRole("listitem");

    expect(lanes).toHaveLength(3);
    expect(lanes[0]!.querySelector(".bar")).toHaveAttribute("data-tone", "ok");
    expect(lanes[1]!.querySelector(".bar")).toHaveAttribute("data-tone", "bad");
    expect(lanes[2]!.querySelector(".bar")).toHaveAttribute("data-tone", "running");
    expect(lanes[0]).toHaveTextContent("40 min · finished");
    expect(lanes[1]).toHaveTextContent("5 min · failed");
    expect(lanes[2]).toHaveTextContent("running");
    expect(within(panel).getByText("A run is one attempt by an agent. The ticket's stage is above.")).toBeInTheDocument();
    expect(within(lanes[0]!).getByTitle(/The run completed/)).toBeInTheDocument();
  });

  it("puts the bars where the runs' times put them", async () => {
    page({ ticket: async () => ({ ...detail, workloads: [run("a", "implementation", "completed", 0, 40), run("b", "review", "completed", 40, 60)] }) });
    const lanes = within(await screen.findByRole("region", { name: "Runs" })).getAllByRole("listitem");
    const style = (i: number) => (lanes[i]!.querySelector(".bar") as HTMLElement).style;

    expect(parseFloat(style(0).left)).toBeCloseTo(0);
    expect(parseFloat(style(0).width)).toBeCloseTo(66.67, 1);
    expect(parseFloat(style(1).left)).toBeCloseTo(66.67, 1);
    expect(parseFloat(style(1).width)).toBeCloseTo(33.33, 1);
  });

  it("marks a long wait as a break", async () => {
    page({
      ticket: async () => ({
        ...detail,
        pullRequest: pull("merged"),
        workloads: [run("a", "implementation", "completed", 0, 40), run("b", "completeness", "completed", 295, 298)],
      }),
    });
    expect(await screen.findByText("4 h 15 m later, after the merge")).toBeInTheDocument();
  });
});

describe("words for a run and for a ticket", () => {
  const mid = { ...detail, pullRequest: pull("open"), workloads: [run("a", "implementation", "completed", 0, 40), run("b", "revision", "running", 50, null)] };

  it("shows a completed run as finished and never as done", async () => {
    page({ ticket: async () => ({ ...detail, workloads: [run("a", "implementation", "completed", 0, 40)] }), verdicts: async () => [] });
    const panel = await screen.findByRole("region", { name: "Runs" });
    expect(within(panel).getAllByText(/finished/).length).toBeGreaterThan(0);
    expect(within(panel).queryByText(/\bdone\b/i)).toBeNull();
    expect(screen.queryByText(/\bdone\b/i)).toBeNull();
  });

  it("does not show a ticket mid-revision as done, though its implementation run finished", async () => {
    page({ ticket: async () => mid, verdicts: async () => [] });
    const where = await screen.findByRole("region", { name: "Where it is" });
    expect(where).toHaveTextContent("Revising");
    expect(screen.queryByText(/\bdone\b/i)).toBeNull();
  });

  it("says done only for a merged and judged ticket, from the track", async () => {
    page({
      ticket: async () => ({ ...detail, pullRequest: pull("merged"), workloads: [run("a", "implementation", "completed", 0, 40), run("g", "completeness", "completed", 60, 63)] }),
    });
    const where = await screen.findByRole("region", { name: "Where it is" });
    expect(await within(where).findByText("Done")).toBeInTheDocument();
  });
});

describe("the gates", () => {
  it("shows chips for the gates and a line under them saying what happened", async () => {
    page();
    const panel = await screen.findByRole("region", { name: "Gates" });
    const chips = within(await within(panel).findByRole("list", { name: "Gates" })).getAllByRole("listitem");
    expect(chips).toHaveLength(2);
    expect(chips[0]).toHaveTextContent("passedformat");
    expect(chips[1]).toHaveTextContent("deferredtest");
    expect(panel).toHaveTextContent("2 gates: 1 passed, 1 deferred. test: timed out after 60s");
  });

  it("says so when no run kept a gate", async () => {
    page({ gates: async () => [] });
    expect(await screen.findByText("No run has kept a gate.")).toBeInTheDocument();
  });
});

describe("the runs panel's states and axis", () => {
  it("words queued, cancelled and timed-out runs, and labels the axis in round minutes", async () => {
    page({
      ticket: async () => ({
        ...detail,
        workloads: [run("a", "implementation", "queued", 0, null), run("b", "revision", "cancelled", 0, 40), run("c", "review", "timed_out", 40, 60)],
      }),
    });
    const panel = await screen.findByRole("region", { name: "Runs" });
    const lanes = within(panel).getAllByRole("listitem");
    expect(lanes[0]).toHaveTextContent("queued");
    expect(lanes[1]).toHaveTextContent("40 min · cancelled");
    expect(lanes[2]).toHaveTextContent("20 min · failed");
  });

  it("labels the axis in round minutes up to what the runs reach", async () => {
    page({ ticket: async () => ({ ...detail, workloads: [run("a", "implementation", "completed", 0, 40), run("b", "review", "completed", 40, 60)] }) });
    const panel = await screen.findByRole("region", { name: "Runs" });
    const labels = [...panel.querySelectorAll(".axis .ticks span")].map((n) => n.textContent);
    expect(labels).toEqual(["0", "15 min", "30 min", "45 min", "1 h"]);
  });

  it("does not say done for a merged ticket that has not been judged", async () => {
    page({
      ticket: async () => ({ ...detail, pullRequest: pull("merged"), workloads: [run("a", "implementation", "completed", 0, 40)] }),
      verdicts: async () => [],
    });
    const where = await screen.findByRole("region", { name: "Where it is" });
    expect(within(where).queryByText("Done")).toBeNull();
  });
});

describe("which text of the ticket a run was given", () => {
  it("is shown for each run that kept it, so that two versions can be told apart", async () => {
    page({
      ticket: async () => ({
        ...detail,
        workloads: [
          { ...run("a", "implementation", "failed", 0, 40), ticketText: "a".repeat(64) },
          { ...run("b", "implementation", "completed", 50, 90), ticketText: "b".repeat(64) },
          run("c", "review", "completed", 91, 95),
        ],
      }),
    });

    await userEvent.click(await screen.findByRole("button", { name: /^Implementation failed/ }));
    await userEvent.click(await screen.findByRole("button", { name: /^Implemented/ }));
    expect(screen.getByRole("group", { name: "implementation run a" })).toHaveTextContent("ticket text aaaaaaa");
    expect(screen.getByRole("group", { name: "implementation run b" })).toHaveTextContent("ticket text bbbbbbb");
    // A review's step is not a run's and names no ticket text.
    expect(screen.queryByRole("group", { name: "review run c" })).toBeNull();
  });
});
