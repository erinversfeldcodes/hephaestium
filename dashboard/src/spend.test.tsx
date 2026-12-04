import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { Run, RunSpend } from "./api";
import { detail, fakeClient, noSpend, unknownProvenance } from "./fixtures";
import { compactTokens, ranked, share, spendLines, tokensByKind, totalOf } from "./spend";
import { TicketDetailPage } from "./views/TicketDetailPage";

const T0 = Date.parse("2026-11-19T09:00:00Z");
const at = (minutes: number) => new Date(T0 + minutes * 60_000).toISOString();
const now = T0 + 5 * 3_600_000;

function spent(usd: number, tokens: number, over: Partial<RunSpend> = {}): RunSpend {
  return { usd, tokens, tokensByKind: { input: tokens * 0.1, output: tokens * 0.05, cacheCreation: tokens * 0.15, cacheRead: tokens * 0.7 }, running: false, ...over };
}
function run(id: string, kind: string, from: number, to: number | null, spend: RunSpend, over: Partial<Run> = {}): Run {
  return { id, kind, state: to === null ? "running" : "completed", approvedBy: "octocat", createdAt: at(from), startedAt: at(from), finishedAt: to === null ? null : at(to), trigger: null, pushed: null, branch: null, failedGate: null, worker: null, did: null, spend, provenance: unknownProvenance, ...over };
}

// The tokens differ in order from the dollars: the implementation costs the most, the judging has the second most tokens.
const runs: Run[] = [
  run("a", "implementation", 0, 41, spent(0.74, 1_300_000)),
  run("b", "review", 41, 46, spent(0.2, 300_000), { lens: "security" }),
  run("c", "review", 46, 55, spent(0.26, 400_000), { lens: "spec" }),
  run("d", "revision", 56, 60, spent(0.43, 600_000)),
  run("e", "completeness", 70, null, spent(0.05, 40_000, { running: true })),
];
const totals = { usd: 0.74 + 0.2 + 0.26 + 0.43 + 0.05, tokens: 2_640_000 };
const withSpend = { ...detail, workloads: runs, spend: { ...detail.spend, totals } };

function page(over: Partial<typeof withSpend> = {}) {
  return render(<TicketDetailPage client={fakeClient({ ticket: async () => ({ ...withSpend, ...over }) })} repository="erinversfeldcodes/gazebolang" number={12} now={now} />);
}

describe("what a run spent, in numbers", () => {
  it("gives a line to each run that spent or goes on, and none to one that spent nothing", () => {
    const lines = spendLines([...runs, run("z", "review", 80, 81, noSpend)]);
    expect(lines.map((l) => l.id)).toEqual(["a", "b", "c", "d", "e"]);
    expect(lines.map((l) => l.label)).toEqual(["Implementation", "Review · security", "Review · spec", "Revision 1", "Judging"]);
  });

  it("ranks by dollars or by tokens, largest first", () => {
    expect(ranked(spendLines(runs), "usd").map((l) => l.id)).toEqual(["a", "d", "c", "b", "e"]);
    expect(ranked(spendLines(runs), "tokens").map((l) => l.id)).toEqual(["a", "d", "c", "b", "e"]);
    expect(ranked(spendLines([run("x", "review", 0, 1, spent(1, 10)), run("y", "review", 0, 1, spent(0.5, 99))]), "tokens").map((l) => l.id)).toEqual(["y", "x"]);
  });

  it("adds the tokens of every run by kind, largest first, and the kinds add up to the tokens", () => {
    const kinds = tokensByKind(runs);
    expect(kinds.map((k) => k.kind)).toEqual(["Cache read", "Cache write", "Input", "Output"]);
    expect(kinds.reduce((n, k) => n + k.tokens, 0)).toBeCloseTo(totalOf(spendLines(runs)).tokens, 3);
  });

  it("says a count of tokens as a person reads it, and sizes a bar against the largest", () => {
    expect([1_300_000, 250_000, 980, 12_345_678].map(compactTokens)).toEqual(["1.3M", "250k", "980", "12M"]);
    expect([share(50, 100), share(100, 100), share(0, 100), share(0.1, 100)]).toEqual([50, 100, 0, 1]);
  });
});

describe("the Runs panel, by time or by tokens", () => {
  it("has two buttons beside its heading, Time pressed to begin with, and the choice follows the press", async () => {
    const user = userEvent.setup();
    page();
    const panel = await screen.findByRole("region", { name: "Runs" });
    const time = within(panel).getByRole("button", { name: "Time" });
    const tokens = within(panel).getByRole("button", { name: "Tokens" });

    expect([time, tokens].map((b) => b.getAttribute("aria-pressed"))).toEqual(["true", "false"]);
    expect(within(panel).queryByRole("list", { name: "Runs by tokens" })).toBeNull();
    expect(panel.querySelector(".lanes")).toBeVisible();

    await user.click(tokens);
    expect([time, tokens].map((b) => b.getAttribute("aria-pressed"))).toEqual(["false", "true"]);
    expect(panel.querySelector(".lanes")).not.toBeVisible();
    expect(within(panel).getByRole("list", { name: "Runs by tokens" })).toBeVisible();

    await user.click(time);
    expect([time, tokens].map((b) => b.getAttribute("aria-pressed"))).toEqual(["true", "false"]);
    expect(panel.querySelector(".lanes")).toBeVisible();
  });

  it("is operated from the keyboard", async () => {
    const user = userEvent.setup();
    page();
    const tokens = within(await screen.findByRole("region", { name: "Runs" })).getByRole("button", { name: "Tokens" });
    tokens.focus();
    await user.keyboard("{Enter}");
    expect(tokens).toHaveAttribute("aria-pressed", "true");
    await user.keyboard(" ");
    expect(tokens).toHaveAttribute("aria-pressed", "true");
  });

  it("ranks the runs by tokens, the largest in the accent, each ending in its tokens and what they cost, with the total under them", async () => {
    const user = userEvent.setup();
    page();
    const panel = await screen.findByRole("region", { name: "Runs" });
    await user.click(within(panel).getByRole("button", { name: "Tokens" }));

    const rows = within(within(panel).getByRole("list", { name: "Runs by tokens" })).getAllByRole("listitem");
    expect(rows.map((r) => r.textContent)).toEqual([
      "Implementation1.3M tokens · $0.74",
      "Revision 1600k tokens · $0.43",
      "Review · spec400k tokens · $0.26",
      "Review · security300k tokens · $0.20",
      "Judging40k tokens · $0.05 · running, so far",
    ]);
    expect(rows.map((r) => r.querySelector("i")?.classList.contains("top"))).toEqual([true, false, false, false, false]);
    expect(rows.map((r) => Math.round(parseFloat((r.querySelector("i") as HTMLElement).style.width)))).toEqual([100, 46, 31, 23, 3]);
    expect(panel).toHaveTextContent("Total 2.6M tokens · $1.68. The dollars are what the ledger recorded for each run.");
  });

  // A check is trusted once it is seen to fail on a planted violation.
  it("fails the check when a run's tokens and cost are swapped", async () => {
    const shows = async (tokens: number, usd: number) => {
      const { unmount } = page({ workloads: [run("a", "implementation", 0, 41, spent(usd, tokens))], spend: { ...detail.spend, totals: { usd, tokens } } });
      await userEvent.click(within(await screen.findByRole("region", { name: "Runs" })).getByRole("button", { name: "Tokens" }));
      const row = (await screen.findByRole("list", { name: "Runs by tokens" })).textContent;
      unmount();
      return row === "Implementation1.3M tokens · $0.74";
    };
    expect(await shows(1_300_000, 0.74)).toBe(true);
    expect(await shows(740_000, 1.3)).toBe(false);
  });
});

describe("where the spend went", () => {
  it("is what the spend figure at the top links to", async () => {
    page();
    const figure = await screen.findByRole("link", { name: "$1.68" });
    expect(figure).toHaveAttribute("href", "#spend-panel");
    expect(document.getElementById("spend-panel")).toBe(screen.getByRole("region", { name: "Where the spend went" }));
  });

  it("ranks dollars by step, each step linking to its step in How it went, and tokens by kind", async () => {
    page();
    const panel = await screen.findByRole("region", { name: "Where the spend went" });

    expect(panel).toHaveTextContent("$1.68 and 2,640,000 tokens over 5 steps.");
    expect(panel).toHaveTextContent("tokens and dollars are kept apart, so a step with more tokens can cost less");
    const steps = within(within(panel).getByRole("list", { name: "Dollars by step" })).getAllByRole("listitem");
    expect(steps.map((r) => r.querySelector(".lbl")?.textContent)).toEqual(["Implementation", "Revision 1", "Review · spec", "Review · security", "Judging"]);
    expect(await within(steps[0]!).findByRole("link", { name: "Implementation" })).toHaveAttribute("href", "#step-a");
    const kinds = within(within(panel).getByRole("list", { name: "Tokens by kind" })).getAllByRole("listitem");
    expect(kinds.map((r) => r.querySelector(".lbl")?.textContent)).toEqual(["Cache read", "Cache write", "Input", "Output"]);
    // Dollars are not split by kind of token, and nothing here pretends it is.
    expect(panel).toHaveTextContent("Dollars are not split by kind of token.");
    expect(within(panel).queryByRole("list", { name: "Dollars by kind" })).toBeNull();
  });

  it("has a table behind it with the same numbers and a total row equal to the ticket's", async () => {
    const user = userEvent.setup();
    page();
    const panel = await screen.findByRole("region", { name: "Where the spend went" });
    await user.click(within(panel).getByText("Show as a table"));

    const table = within(panel).getByRole("table", { name: "Spend by step" });
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows.map((r) => r.textContent)).toEqual([
      "Implementation$0.741,300,000 tokens",
      "Revision 1$0.43600,000 tokens",
      "Review · spec$0.26400,000 tokens",
      "Review · security$0.20300,000 tokens",
      "Judging$0.0540,000 tokens",
      "Total$1.682,640,000 tokens",
    ]);
    const kinds = within(within(panel).getByRole("table", { name: "Tokens by kind" })).getAllByRole("row");
    expect(kinds.at(-1)).toHaveTextContent("Total2,640,000 tokens");
    // The table's total is the ticket's, which the API says is the sum of its runs.
    expect(rows.at(-1)).toHaveTextContent(`$${totals.usd.toFixed(2)}${new Intl.NumberFormat("en-US").format(totals.tokens)} tokens`);
  });

  it("fails the check when the table's total is not the ticket's", () => {
    const sum = totalOf(spendLines(runs));
    const tableTotalIsTheTickets = (usd: number, tokens: number) => usd.toFixed(2) === totals.usd.toFixed(2) && tokens === totals.tokens;
    expect(tableTotalIsTheTickets(sum.usd, sum.tokens)).toBe(true);
    expect(tableTotalIsTheTickets(sum.usd + 0.1, sum.tokens)).toBe(false);
  });

  it("says so when nothing was spent", async () => {
    page({ workloads: [run("a", "implementation", 0, 41, noSpend)], spend: { ...detail.spend, totals: { usd: 0, tokens: 0 } } });
    expect(await screen.findByText("Nothing has been spent on this ticket.")).toBeInTheDocument();
  });
});
