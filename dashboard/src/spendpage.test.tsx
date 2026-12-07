import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Client, OverviewDay, SpendOverview, Totals } from "./api";
import { fakeClient } from "./fixtures";
import { byRepository, changeWords, columns, dayOf, headline, lastDays, reviewShare } from "./spendpage";
import { SpendPage } from "./views/SpendPage";

const now = Date.parse("2026-11-20T15:00:00Z");
const day = (n: number) => dayOf(now - n * 86_400_000);

/** What a repository spent on a day, as the API says it: dollars, and tokens a thousand to a dollar. */
const usd = (dollars: number): Totals => ({ usd: dollars, tokens: dollars * 1000 });

/** The overview of what some repositories spent on some days, and of which kind of step, as the API writes it. */
function overviewOf(
  spent: ReadonlyMap<string, readonly (readonly [number, number])[]>,
  options: { readonly review?: number; readonly finished?: Readonly<Record<number, number>>} = {},
): SpendOverview {
  const days = new Map<string, { repos: Record<string, Totals>; usd: number; ago: number }>();
  for (const [repository, rows] of spent) {
    for (const [ago, dollars] of rows) {
      const entry = days.get(day(ago)) ?? { repos: {}, usd: 0, ago };
      entry.repos[repository] = usd(dollars);
      entry.usd += dollars;
      days.set(day(ago), entry);
    }
  }
  const review = options.review ?? 0;
  const rows: OverviewDay[] = [...days]
    .sort(([a], [b]) => (a < b ? 1 : -1))
    .map(([name, entry]) => ({
      day: name,
      totals: usd(entry.usd),
      byRepository: entry.repos,
      byKind: { implementation: usd(entry.usd * (1 - review)), review: usd(entry.usd * review) },
      runsFinished: options.finished?.[entry.ago] ?? 1,
    }));
  return { days: rows, repositories: {}, byKind: {}, totals: {} };
}

// Today, yesterday, a day 5 days ago, and 20 days ago (in the 14 before).
const spent_ = overviewOf(
  new Map([
    ["o/hephaestium", [[0, 21.4], [1, 10], [5, 15], [20, 30]]],
    ["o/gazebolang", [[0, 0.6], [5, 1], [20, 20]]],
    ["o/athenaeum", [[3, 4.2]]],
  ]),
  { review: 0.25, finished: { 0: 4 } },
);

describe("the days the page looks over", () => {
  it("are the last 14 up to today, oldest first, and none that has not happened", () => {
    const days = lastDays(now);
    expect(days).toHaveLength(14);
    expect(days[0]).toBe("2026-11-07");
    expect(days.at(-1)).toBe("2026-11-20");
    expect(days.every((d) => d <= "2026-11-20")).toBe(true);
    expect(new Set(days).size).toBe(14);
  });

  it("has one column for each, today's marked, the days of all repositories summed, and a day with no spend a column of nothing, not a gap", () => {
    const cols = columns(spent_.days, now);
    expect(cols).toHaveLength(14);
    expect(cols.at(-1)).toEqual({ day: "2026-11-20", usd: 22, today: true });
    expect(cols.filter((c) => c.today)).toHaveLength(1);
    expect(cols.find((c) => c.day === day(5))?.usd).toBe(16);
    expect(cols.find((c) => c.day === day(2))?.usd).toBe(0);
  });

  it("counts a day in one column only, and the days sum to the headline", () => {
    const cols = columns(spent_.days, now);
    expect(new Set(cols.map((c) => c.day)).size).toBe(cols.length);
    const figures = headline(spent_.days, now);
    expect(cols.reduce((n, c) => n + c.usd, 0)).toBeCloseTo(figures.last, 6);
    // Spend 20 days ago is in the 14 before, and in no column.
    expect(cols.some((c) => c.day === day(20))).toBe(false);
  });

  it("has the repositories summing to the total, largest first", () => {
    const rows = byRepository(spent_.days, now);
    expect(rows.map((r) => r.repository)).toEqual(["o/hephaestium", "o/athenaeum", "o/gazebolang"]);
    expect(rows.reduce((n, r) => n + r.usd, 0)).toBeCloseTo(headline(spent_.days, now).last, 6);
    expect(rows.map((r) => r.usd.toFixed(2))).toEqual(["46.40", "4.20", "1.60"]);
  });
});

describe("the figures at the top", () => {
  it("are spend over the last 14 days and its change on the 14 before, and spend today", () => {
    const figures = headline(spent_.days, now);
    expect(figures.last).toBeCloseTo(52.2, 6);
    expect(figures.before).toBeCloseTo(50, 6);
    expect(figures.change).toBe(4);
    expect(figures.today).toBeCloseTo(22, 6);
  });

  it("counts the runs that finished on the day row of today's UTC date, and none for a day with no row", () => {
    expect(headline(spent_.days, now).finishedToday).toBe(4);
    // Just before midnight UTC the date is still the 20th; just after, it is the 21st, which has no row yet.
    expect(headline(spent_.days, Date.parse("2026-11-20T23:59:59Z")).finishedToday).toBe(4);
    expect(headline(spent_.days, Date.parse("2026-11-21T00:00:01Z")).finishedToday).toBe(0);
  });

  it("is the share of the last 14 days' spend that was review, from the ledger's own kinds, and none when nothing was spent", () => {
    expect(reviewShare(spent_.days, now)).toBeCloseTo(0.25, 6);
    // Spend in the 14 before is not part of it.
    const old = overviewOf(new Map([["o/r", [[20, 30]]]]), { review: 0.9 });
    expect(reviewShare(old.days, now)).toBeNull();
    expect(reviewShare([], now)).toBeNull();
    // A window with spend but none on review is a share of nothing, not an absent one.
    expect(reviewShare(overviewOf(new Map([["o/r", [[1, 5]]]])).days, now)).toBe(0);
  });

  it("says the change in words, and when there is nothing to compare", () => {
    expect([18, -5, 0, null].map(changeWords)).toEqual(["+18% on the 14 before", "−5% on the 14 before", "no change on the 14 before", "nothing was spent in the 14 before"]);
  });
});

describe("the spend page", () => {
  const client = (over: Parameters<typeof fakeClient>[0] = {}) =>
    fakeClient({
      spendOverview: async () => spent_,
      mergedTickets: async () => ({ days: 14, merged: 1, known: 1, usd: { total: 2.35, mean: 2.35, median: 2.35 } }),
      spendDays: async () => [],
      ...over,
    });
  const page = (over: Parameters<typeof fakeClient>[0] = {}) => render(<SpendPage client={client(over)} repository={null} now={now} />);

  it("shows every repository at once from one request for the overview, and not one request for each repository", async () => {
    const spendOverview = vi.fn<Client["spendOverview"]>(async () => spent_);
    const spendDays = vi.fn<Client["spendDays"]>(async () => []);
    page({ spendOverview, spendDays });
    expect(await screen.findByText("All repositories, last 14 days.")).toBeInTheDocument();
    const tiles = document.querySelector(".tiles")!;
    expect(tiles).toHaveTextContent("Last 14 days$52.20+4% on the 14 before");
    expect(tiles).toHaveTextContent("Today$22.00");
    expect(tiles).toHaveTextContent("Per merged ticket$2.35median of 1");
    expect(screen.queryByText("Choose a repository.")).toBeNull();
    // The 14 before are in the same request: twice the window.
    expect(spendOverview).toHaveBeenCalledExactlyOnceWith(28);
    expect(spendDays).not.toHaveBeenCalled();
  });

  it("shows the share of spend that went on review, and the runs that finished today", async () => {
    page();
    await screen.findByText("All repositories, last 14 days.");
    const tiles = document.querySelector(".tiles")!;
    expect(tiles).toHaveTextContent("Reviews25%of the last 14 days' spend");
    expect(tiles).toHaveTextContent("Runs finished today4UTC date");
  });

  it("says it cannot say a share when nothing was spent, and shows no runs finished when none ended today", async () => {
    page({ spendOverview: async () => overviewOf(new Map([["o/r", [[20, 30]]]])) });
    await screen.findByText("All repositories, last 14 days.");
    const tiles = document.querySelector(".tiles")!;
    expect(tiles).toHaveTextContent("Reviews-nothing was spent in the last 14 days");
    expect(tiles).toHaveTextContent("Runs finished today0");
  });

  it("says the per-ticket figure is not read when the control plane could not serve it, and never reads the tickets for it", async () => {
    const tickets = vi.fn<Client["tickets"]>(async () => []);
    page({ tickets, mergedTickets: async () => Promise.reject(new Error("down")) });
    await screen.findByText("All repositories, last 14 days.");
    await waitFor(() => expect(document.querySelector(".tiles")).toHaveTextContent("Per merged ticketnot readthe control plane did not say"));
    expect(tickets).not.toHaveBeenCalled();
  });

  it("shows the median the control plane served from its own endpoint, asked for the 14 days", async () => {
    const mergedTickets = vi.fn<Client["mergedTickets"]>(async () => ({ days: 14, merged: 3, known: 2, usd: { total: 5, mean: 2.5, median: 2.5 } }));
    page({ mergedTickets });
    await waitFor(() => expect(document.querySelector(".tiles")).toHaveTextContent("Per merged ticket$2.50median of 2, 1 of 3 merged not known"));
    expect(mergedTickets).toHaveBeenCalledExactlyOnceWith(14);
  });

  it("says none when no ticket merged, and not known when some merged and none has a spend", async () => {
    page({ mergedTickets: async () => ({ days: 14, merged: 0, known: 0, usd: null }) });
    await waitFor(() => expect(document.querySelector(".tiles")).toHaveTextContent("Per merged ticketnonenone merged in 14 days"));
    cleanup();
    page({ mergedTickets: async () => ({ days: 14, merged: 2, known: 0, usd: null }) });
    await waitFor(() => expect(document.querySelector(".tiles")).toHaveTextContent("Per merged ticketnot known2 merged, none with a spend"));
  });

  it("draws a column for each day, today's in the accent, each naming its day and amount", async () => {
    page();
    const chart = await screen.findByRole("list", { name: "Spend per day, last 14 days" });
    const cols = within(chart).getAllByRole("listitem");
    expect(cols).toHaveLength(14);
    expect(cols.at(-1)).toHaveClass("today");
    expect(cols.filter((c) => c.classList.contains("today"))).toHaveLength(1);
    expect(cols.at(-1)).toHaveAccessibleName("Today, Nov 20: $22.00");
    expect(cols[0]).toHaveAccessibleName("Nov 7: $0.00");
    // Each can be focused, which shows what it names.
    expect(cols.every((c) => c.getAttribute("tabindex") === "0")).toBe(true);
    // A day with no spend is the minimum height and not a gap: it is still a column.
    expect(parseFloat(cols[0]!.style.height)).toBe(0);
    expect(parseFloat(cols.at(-1)!.style.height)).toBe(100);
  });

  it("ranks the repositories, the largest in the accent, each linking to its own spend view", async () => {
    page();
    const list = await screen.findByRole("list", { name: "Spend by repository" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((r) => r.textContent)).toEqual(["o/hephaestium$46.40", "o/athenaeum$4.20", "o/gazebolang$1.60"]);
    expect(rows[0]!.querySelector("i")).toHaveClass("top");
    expect(rows[1]!.querySelector("i")).not.toHaveClass("top");
    expect(within(rows[0]!).getByRole("link", { name: "o/hephaestium" })).toHaveAttribute("href", "/spend?repository=o%2Fhephaestium");
  });

  it("has the same numbers in a table behind each chart, with the totals", async () => {
    page();
    const days = await screen.findByRole("table", { name: "Spend per day" });
    const total = within(days).getAllByRole("row").at(-1)!;
    expect(total).toHaveTextContent("Total$52.20");
    expect(within(days).getAllByRole("row")[1]).toHaveTextContent("2026-11-20$22.00");
    const repositories = screen.getByRole("table", { name: "Spend by repository" });
    expect(within(repositories).getAllByRole("row").at(-1)).toHaveTextContent("Total$52.20");
  });

  it("says when nothing was spent in any repository, and keeps the view of one repository as it was", async () => {
    const { unmount } = render(<SpendPage client={fakeClient({ spendOverview: async () => ({ days: [], repositories: {}, byKind: {}, totals: {} }) })} repository={null} now={now} />);
    expect(await screen.findByText("Nothing was spent in any repository in the last 28 days.")).toBeInTheDocument();
    unmount();

    render(
      <SpendPage
        client={client({ spendDays: async () => [{ day: "2026-11-20", totals: { usd: 21.4, tokens: 21400 } }] })}
        repository="o/hephaestium"
        now={now}
      />,
    );
    expect(await screen.findByRole("row", { name: /2026-11-20/ })).toHaveTextContent("$21.40 and 21,400 tokens");
    expect(screen.getByRole("link", { name: "All repositories" })).toHaveAttribute("href", "/spend");
  });

  // A check is trusted once it is seen to fail on a planted violation.
  const counted = (cols: readonly { day: string }[]) => new Set(cols.map((c) => c.day)).size === cols.length;
  it("fails the checks when a day is counted in two columns, today's is the wrong one, or the repositories do not sum", () => {
    const cols = columns(spent_.days, now);
    expect(counted(cols)).toBe(true);
    expect(counted([...cols.slice(0, 13), cols[12]!])).toBe(false);

    expect(cols.findIndex((c) => c.today)).toBe(cols.length - 1);
    expect([...cols].reverse().findIndex((c) => c.today)).not.toBe(cols.length - 1);

    const sum = (rows: readonly { usd: number }[]) => rows.reduce((n, r) => n + r.usd, 0);
    const rows = byRepository(spent_.days, now);
    expect(sum(rows)).toBeCloseTo(headline(spent_.days, now).last, 6);
    expect(sum(rows.slice(1))).not.toBeCloseTo(headline(spent_.days, now).last, 6);
  });

  it("fails the check on the share when it is taken of all the days and not the last 14, and on the runs when yesterday's row is read", () => {
    const wrongWindow = overviewOf(new Map([["o/r", [[1, 10], [20, 30]]]]), { review: 0.5 });
    expect(reviewShare(wrongWindow.days, now)).toBeCloseTo(0.5, 6);
    const yesterday = spent_.days.find((d) => d.day === day(1))!.runsFinished;
    expect(yesterday).toBe(1);
    expect(headline(spent_.days, now).finishedToday).not.toBe(yesterday);
  });
});
