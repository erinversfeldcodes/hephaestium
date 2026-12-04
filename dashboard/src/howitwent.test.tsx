import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { Gate, LensFinding, PullRequest, ReviewEffort, Run } from "./api";
import { detail, fakeClient, noSpend, unknownProvenance } from "./fixtures";
import { TicketDetailPage } from "./views/TicketDetailPage";

const T0 = Date.parse("2026-11-19T09:00:00Z");
const at = (minutes: number) => new Date(T0 + minutes * 60_000).toISOString();
const now = T0 + 100 * 60_000;

function run(id: string, kind: string, state: string, from: number, to: number | null, over: Partial<Run> = {}): Run {
  return { id, kind, state, approvedBy: "octocat", createdAt: at(from), startedAt: at(from), finishedAt: to === null ? null : at(to), trigger: null, pushed: null, branch: null, failedGate: null, worker: null, did: null, spend: noSpend, provenance: unknownProvenance, ...over };
}
const sha = (c: string) => c.repeat(40);
const pushed = (c: string) => ({ sha: sha(c), url: `https://github.com/erinversfeldcodes/gazebolang/commit/${sha(c)}` });
const pull: PullRequest = { number: 326, url: "https://github.com/erinversfeldcodes/gazebolang/pull/326", state: "open", checks: "pending" };
const finding = (title: string, over: Partial<LensFinding> = {}): LensFinding => ({
  title,
  severity: "high",
  blocking: true,
  state: "resolved",
  location: { path: "test/api_test.exs", line: 612 },
  evidence: null,
  revision: null,
  raisedRound: 1,
  rounds: [1],
  fixedRound: 2,
  commentUrl: "https://github.com/erinversfeldcodes/gazebolang/pull/326#issuecomment-9",
  ...over,
});

// An implementation that failed a gate, a revision for it, one review round of two lenses,
// a revision for what blocked, and a second round that is still being read.
const runs: Run[] = [
  run("a", "implementation", "completed", 0, 34, { pushed: pushed("a"), failedGate: "format-rust", did: "Stopped at the format-rust gate.", spend: { ...noSpend, usd: 0.62, tokens: 100 } }),
  run("b", "revision", "completed", 35, 43, { pushed: pushed("b"), did: "Answered 1 finding and pushed bbbbbbb.", trigger: { kind: "gate_failed", gate: "format-rust" } }),
  run("c", "review", "completed", 44, 50, { lens: "security" }),
  run("d", "review", "completed", 44, 50, { lens: "spec" }),
  run("e", "revision", "completed", 51, 63, { pushed: pushed("c"), trigger: { kind: "review_blocked", lens: "security", findings: 1 } }),
  run("f", "review", "completed", 64, 70, { lens: "security" }),
  run("g", "review", "running", 64, null, { lens: "spec" }),
];
const effort: ReviewEffort = {
  localRounds: 0,
  reviews: 4,
  revisions: 2,
  lenses: [
    { lens: "security", reviews: 2, found: 1, resolved: 1, remaining: 0, findings: [finding("Two tests reuse the same workload id")] },
    { lens: "spec", reviews: 1, found: 1, resolved: 0, remaining: 1, findings: [finding("Name the helper for what it orders", { severity: "low", blocking: false, state: "remaining", fixedRound: null, location: null })] },
  ],
};
const failedGate: Gate = { name: "format-rust", outcome: "failed", reason: null, ciCheck: null, durationMs: 9, exitCode: 1, output: "cargo fmt --check exited with code 1", omittedLines: 0 };

function page(overrides: Parameters<typeof fakeClient>[0] = {}) {
  return render(
    <TicketDetailPage
      client={fakeClient({
        ticket: async () => ({ ...detail, pullRequest: pull, workloads: runs }),
        reviewEffort: async () => effort,
        verdicts: async () => [],
        gates: async (id) => (id === "a" ? [failedGate] : []),
        ...overrides,
      })}
      repository="erinversfeldcodes/gazebolang"
      number={12}
      now={now}
    />,
  );
}

const panel = () => screen.findByRole("region", { name: "How it went" });
const stepNames = (list: HTMLElement) => within(list).getAllByRole("button").map((b) => b.querySelector("b")?.textContent);

describe("How it went", () => {
  it("lists the steps in order: the run, the gate that failed, each revision and each review round", async () => {
    page();
    const steps = within(await panel()).getByRole("list", { name: "Steps" });

    expect(stepNames(steps)).toEqual([
      "Implemented",
      "Gate failed: format-rust",
      "Revision 1",
      "Review, round 1",
      "Revision 2",
      "Review, round 2",
      "CI: checks running",
    ]);
    expect(steps).toHaveTextContent("Next: CI on the new commit, then merge when it passes and the reviews approve.");
  });

  it("says why each revision started, on that revision", async () => {
    page();
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    const revision = (n: number) => within(steps).getByRole("button", { name: new RegExp(`^Revision ${n}`) });

    expect(revision(1)).toHaveTextContent("because format-rust failed");
    expect(revision(2)).toHaveTextContent("because review found 1 issue that blocks");
    expect(within(steps).getByRole("button", { name: /^Implemented/ })).not.toHaveTextContent("because");
  });

  it("opens a step to what happened, and closes it again, from the keyboard", async () => {
    const user = userEvent.setup();
    page();
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    const first = within(steps).getByRole("button", { name: /^Implemented/ });

    expect(first).toHaveAttribute("aria-expanded", "false");
    expect(first).toHaveTextContent("Show");
    first.focus();
    await user.keyboard("{Enter}");
    expect(first).toHaveAttribute("aria-expanded", "true");
    expect(first).toHaveTextContent("Hide");
    const group = within(steps).getByRole("group", { name: "implementation run a" });
    expect(group).toHaveTextContent("The run finished and pushed commit aaaaaaa.");
    expect(within(group).getByRole("link", { name: "Commit aaaaaaa ↗" })).toHaveAttribute("href", pushed("a").url);
    expect(within(group).getByRole("button", { name: "Read what the agent said" })).toBeInTheDocument();

    await user.keyboard(" ");
    expect(first).toHaveAttribute("aria-expanded", "false");
    expect(within(steps).queryByRole("group", { name: "implementation run a" })).toBeNull();
  });

  describe("what a run did, in a sentence", () => {
    // The sentence an opened step shows, by the step's own button, or null when it shows none.
    const didOf = async (button: RegExp, over: Parameters<typeof page>[0] = {}) => {
      const user = userEvent.setup();
      const { unmount } = page(over);
      const steps = within(await panel()).getByRole("list", { name: "Steps" });
      await user.click(within(steps).getByRole("button", { name: button }));
      const said = within(steps).getAllByRole("group").flatMap((g) => [...g.querySelectorAll(".did")].map((el) => el.textContent));
      unmount();
      return said;
    };

    it("is shown in the step of the run that did it, under what it did", async () => {
      expect(await didOf(/^Implemented/)).toEqual(["What it did: Stopped at the format-rust gate."]);
      expect(await didOf(/^Revision 1/)).toEqual(["What it did: Answered 1 finding and pushed bbbbbbb."]);
    });

    it("is not shown on the wrong step: each step has its own sentence and not another's", async () => {
      expect(await didOf(/^Implemented/)).not.toContain("What it did: Answered 1 finding and pushed bbbbbbb.");
      expect(await didOf(/^Revision 1/)).not.toContain("What it did: Stopped at the format-rust gate.");
    });

    it("is left out when the run has none, and never guessed", async () => {
      const bare = runs.map((r) => (r.id === "a" ? { ...r, did: null } : r));
      expect(await didOf(/^Implemented/, { ticket: async () => ({ ...detail, pullRequest: pull, workloads: bare }) })).toEqual([]);
    });
  });

  it("opens a gate to its output, and says it started the revision", async () => {
    const user = userEvent.setup();
    page();
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    await user.click(within(steps).getByRole("button", { name: /^Gate failed: format-rust/ }));

    expect(within(steps).getByLabelText("Output of format-rust")).toHaveTextContent("cargo fmt --check exited with code 1");
    expect(steps).toHaveTextContent("Hephaestium started a revision because of this.");
  });

  it("lists the steps, with the gate that failed, before any gate has been read", async () => {
    page({ gates: () => new Promise(() => {}) });
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    expect(within(steps).getByRole("button", { name: /^Gate failed: format-rust/ })).toBeInTheDocument();
  });

  it("still has the gate that failed when the gates could not be read, and says its output was not kept", async () => {
    const user = userEvent.setup();
    page({ gates: async () => Promise.reject(new Error("unreachable")) });
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    await user.click(within(steps).getByRole("button", { name: /^Gate failed: format-rust/ }));

    expect(steps).toHaveTextContent("The gate's output was not kept.");
    expect(steps).toHaveTextContent("Hephaestium started a revision because of this.");
  });

  it("shows a finding a revision fixed as fixed in it, and one still made as open, each with its lens, place and comment", async () => {
    const user = userEvent.setup();
    page();
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    await user.click(within(steps).getByRole("button", { name: /^Review, round 1/ }));

    const findings = within(steps).getByRole("list", { name: "Findings of this round" });
    const [fixed] = within(findings).getAllByRole("listitem");
    expect(fixed).toHaveTextContent("High · blocks");
    expect(fixed).toHaveTextContent("Two tests reuse the same workload id");
    expect(fixed).toHaveTextContent("Fixed in revision 2");
    expect(fixed).toHaveTextContent("security · test/api_test.exs:612");
    expect(within(fixed!).getByRole("link", { name: /Comment on the PR/ })).toHaveAttribute("href", "https://github.com/erinversfeldcodes/gazebolang/pull/326#issuecomment-9");

    // Round 2 is being read, so it is open already, and the finding still made there is open.
    const second = within(steps).getByRole("list", { name: "Findings of this round" });
    expect(second).toBeInTheDocument();
  });

  it("opens by itself the step that is still going on, and marks it with words as well as colour", async () => {
    page();
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    const going = within(steps).getByRole("button", { name: /^Review, round 2/ });

    expect(going).toHaveAttribute("aria-expanded", "true");
    expect(going).toHaveTextContent("spec lens reading now");
  });

  it("leaves a revision's reason out when it was kept before reasons were recorded", async () => {
    page({ ticket: async () => ({ ...detail, workloads: [runs[0]!, { ...runs[1]!, trigger: { kind: "unknown" as const } }] }) });
    const steps = within(await panel()).getByRole("list", { name: "Steps" });
    expect(within(steps).getByRole("button", { name: /^Revision 1/ })).not.toHaveTextContent("because");
  });

  it("is reached from a bar's label in the Runs panel, which opens the step it names", async () => {
    const user = userEvent.setup();
    page();
    await panel();
    const runsPanel = await screen.findByRole("region", { name: "Runs" });
    const link = within(runsPanel).getByRole("link", { name: "Implementation" });
    expect(link).toHaveAttribute("href", "#step-a");

    window.location.hash = "#step-a";
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    await user.click(document.body);
    expect(within(await panel()).getByRole("button", { name: /^Implemented/ })).toHaveAttribute("aria-expanded", "true");
    // Each lens of a round names the round's step.
    expect(within(runsPanel).getAllByRole("link", { name: /^Review/ }).map((a) => a.getAttribute("href"))).toEqual(["#step-c", "#step-c", "#step-f", "#step-f"]);
    window.location.hash = "";
  });

  it("is on every ticket, and replaces the panels for what the agent said and for review effort", async () => {
    page();
    await panel();
    expect(screen.queryByRole("heading", { name: "What the agent said" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Review effort" })).toBeNull();
  });
});
