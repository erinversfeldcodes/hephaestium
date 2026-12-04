import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { SpendDay, TicketSummary } from "./api";
import { fakeClient, summary } from "./fixtures";
import { byRepository, changeWords, columns, dayOf, headline, lastDays, median } from "./spendpage";
import { SpendPage } from "./views/SpendPage";

const now = Date.parse("2026-11-20T15:00:00Z");
const day = (n: number) => dayOf(now - n * 86_400_000);
const spent = (n: number, usd: number): SpendDay => ({ day: day(n), totals: { usd, tokens: usd * 1000 } });

const spent_ = new Map<string, readonly SpendDay[]>([
  // Today, yesterday, a day 5 days ago, and 20 days ago (in the 14 before).
  ["o/hephaestium", [spent(0, 21.4), spent(1, 10), spent(5, 15), spent(20, 30)]],
  ["o/gazebolang", [spent(0, 0.6), spent(5, 1), spent(20, 20)]],
  ["o/athenaeum", [spent(3, 4.2)]],
]);
const merged = (n: number, usd: number, at: string | null): TicketSummary => ({ ...summary, number: n, spendUsd: usd, mergedAt: at });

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
    const cols = columns(spent_, now);
    expect(cols).toHaveLength(14);
    expect(cols.at(-1)).toEqual({ day: "2026-11-20", usd: 22, today: true });
    expect(cols.filter((c) => c.today)).toHaveLength(1);
    expect(cols.find((c) => c.day === day(5))?.usd).toBe(16);
    expect(cols.find((c) => c.day === day(2))?.usd).toBe(0);
  });

  it("counts a day in one column only, and the days sum to the headline", () => {
    const cols = columns(spent_, now);
    expect(new Set(cols.map((c) => c.day)).size).toBe(cols.length);
    const figures = headline(spent_, [], now);
    expect(cols.reduce((n, c) => n + c.usd, 0)).toBeCloseTo(figures.last, 6);
    // Spend 20 days ago is in the 14 before, and in no column.
    expect(cols.some((c) => c.day === day(20))).toBe(false);
  });

  it("has the repositories summing to the total, largest first", () => {
    const rows = byRepository(spent_, now);
    expect(rows.map((r) => r.repository)).toEqual(["o/hephaestium", "o/athenaeum", "o/gazebolang"]);
    expect(rows.reduce((n, r) => n + r.usd, 0)).toBeCloseTo(headline(spent_, [], now).last, 6);
    expect(rows.map((r) => r.usd.toFixed(2))).toEqual(["46.40", "4.20", "1.60"]);
  });
});

describe("the figures at the top", () => {
  it("are spend over the last 14 days and its change on the 14 before, and spend today", () => {
    const figures = headline(spent_, [], now);
    expect(figures.last).toBeCloseTo(52.2, 6);
    expect(figures.before).toBeCloseTo(50, 6);
    expect(figures.change).toBe(4);
    expect(figures.today).toBeCloseTo(22, 6);
  });

  it("is the median of what a ticket merged in the last 14 days spent, each counted once", () => {
    const tickets = [
      merged(1, 1, `${day(2)}T10:00:00Z`),
      merged(2, 3, `${day(3)}T10:00:00Z`),
      merged(3, 10, `${day(1)}T10:00:00Z`),
      merged(4, 100, `${day(30)}T10:00:00Z`),
      merged(5, 50, null),
    ];
    const figures = headline(spent_, tickets, now);
    expect(figures.perTicket).toBe(3);
    expect(figures.merged).toBe(3);
    expect(headline(spent_, [], now).perTicket).toBeNull();
  });

  it("takes the middle of two for an even number, and nothing for none", () => {
    expect(median([4, 1, 3, 2])).toBe(2.5);
    expect(median([])).toBeNull();
  });

  it("says the change in words, and when there is nothing to compare", () => {
    expect([18, -5, 0, null].map(changeWords)).toEqual(["+18% on the 14 before", "−5% on the 14 before", "no change on the 14 before", "nothing was spent in the 14 before"]);
  });
});

describe("the spend page", () => {
  const client = (over: Parameters<typeof fakeClient>[0] = {}) =>
    fakeClient({
      tickets: async () => [
        { ...summary, repository: "o/hephaestium", number: 1, mergedAt: `${day(2)}T10:00:00Z`, spendUsd: 2.35 },
        { ...summary, repository: "o/gazebolang", number: 2 },
        { ...summary, repository: "o/athenaeum", number: 3 },
      ],
      spendDays: async (repository) => spent_.get(repository) ?? [],
      ...over,
    });
  const page = () => render(<SpendPage client={client()} repository={null} now={now} />);

  it("shows every repository at once, with its figures, without asking which to look at", async () => {
    page();
    expect(await screen.findByText("All repositories, last 14 days.")).toBeInTheDocument();
    const tiles = document.querySelector(".tiles")!;
    expect(tiles).toHaveTextContent("Last 14 days$52.20+4% on the 14 before");
    expect(tiles).toHaveTextContent("Today$22.00");
    expect(tiles).toHaveTextContent("Per merged ticket$2.35median of 1");
    expect(screen.queryByText("Choose a repository.")).toBeNull();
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

  it("says when no repository has had a run, and keeps the view of one repository as it was", async () => {
    const { unmount } = render(<SpendPage client={fakeClient({ tickets: async () => [] })} repository={null} now={now} />);
    expect(await screen.findByText("No repository has had a run yet.")).toBeInTheDocument();
    unmount();

    render(<SpendPage client={client()} repository="o/hephaestium" now={now} />);
    expect(await screen.findByRole("row", { name: /2026-11-20/ })).toHaveTextContent("$21.40 and 21,400 tokens");
    expect(screen.getByRole("link", { name: "All repositories" })).toHaveAttribute("href", "/spend");
  });

  // A check is trusted once it is seen to fail on a planted violation.
  const counted = (cols: readonly { day: string }[]) => new Set(cols.map((c) => c.day)).size === cols.length;
  it("fails the checks when a day is counted in two columns, today's is the wrong one, or the repositories do not sum", () => {
    const cols = columns(spent_, now);
    expect(counted(cols)).toBe(true);
    expect(counted([...cols.slice(0, 13), cols[12]!])).toBe(false);

    expect(cols.findIndex((c) => c.today)).toBe(cols.length - 1);
    expect([...cols].reverse().findIndex((c) => c.today)).not.toBe(cols.length - 1);

    const sum = (rows: readonly { usd: number }[]) => rows.reduce((n, r) => n + r.usd, 0);
    const rows = byRepository(spent_, now);
    expect(sum(rows)).toBeCloseTo(headline(spent_, [], now).last, 6);
    expect(sum(rows.slice(1))).not.toBeCloseTo(headline(spent_, [], now).last, 6);
  });
});
