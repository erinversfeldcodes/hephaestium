import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { TicketSummary, TrackRun } from "./api";
import { byStep, defaults, defaultSort, parsePreferences, pressed, sortTickets, stepOf, STORAGE_KEY } from "./boardview";
import { fakeClient, summary } from "./fixtures";
import { BoardPage } from "./views/BoardPage";

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const track = (kind: string, state: string, at: string, lens: string | null = null): TrackRun => ({ kind, state, lens, at, failedGate: null, verdict: null });
const pull = (number: number, checks: "pending" | "passing") => ({ number, url: `https://example.test/${number}`, state: "open" as const, checks });

function ticket(repository: string, number: number, minutes: number, over: Partial<TicketSummary> = {}): TicketSummary {
  const at = ago(minutes);
  return { ...summary, repository, number, title: `${repository}#${number}`, latest: { id: "w", state: "running", kind: "implementation", at }, runs: [track("implementation", "running", at)], spendUsd: 1, workloads: 1, ...over };
}

// Each of these is first under a different column: the order differs by every one.
const A = ticket("o/a", 3, 10, { spendUsd: 5, workloads: 2 });
const B = ticket("o/b", 1, 60, { spendUsd: 1, pullRequest: pull(20, "pending"), runs: [track("implementation", "completed", ago(70)), track("review", "running", ago(60), "spec")] });
const C = ticket("o/a", 1, 30, { spendUsd: 3, pullRequest: pull(7, "pending"), runs: [track("implementation", "completed", ago(40)), track("review", "completed", ago(35), "spec")] });
const all = [B, C, A];

const numbers = (list: readonly TicketSummary[]) => list.map((t) => `${t.repository}#${t.number}`);

describe("the order of a section's rows", () => {
  it("is most recently changed first until a column is pressed", () => {
    expect(numbers(sortTickets(all, defaultSort))).toEqual(["o/a#3", "o/a#1", "o/b#1"]);
  });

  it.each([
    ["ticket", "asc", ["o/a#1", "o/a#3", "o/b#1"]],
    ["ticket", "desc", ["o/b#1", "o/a#3", "o/a#1"]],
    ["step", "asc", ["o/a#3", "o/b#1", "o/a#1"]],
    ["step", "desc", ["o/a#1", "o/b#1", "o/a#3"]],
    ["pr", "asc", ["o/a#1", "o/b#1", "o/a#3"]],
    ["pr", "desc", ["o/b#1", "o/a#1", "o/a#3"]],
    ["spend", "desc", ["o/a#3", "o/a#1", "o/b#1"]],
    ["spend", "asc", ["o/b#1", "o/a#1", "o/a#3"]],
    ["changed", "asc", ["o/b#1", "o/a#1", "o/a#3"]],
  ] as const)("sorts by %s %s", (by, dir, order) => {
    expect(numbers(sortTickets(all, { by, dir }))).toEqual(order);
  });

  it("presses a column to sort by it, and again to reverse it", () => {
    const once = pressed(defaultSort, "spend");
    expect(once).toEqual({ by: "spend", dir: "desc" });
    expect(pressed(once, "spend")).toEqual({ by: "spend", dir: "asc" });
    expect(pressed(pressed(once, "spend"), "ticket")).toEqual({ by: "ticket", dir: "asc" });
  });

  it("puts each ticket under the step it is on, in step order, leaving out the steps with none", () => {
    expect(stepOf(A)).toBe("run");
    expect(stepOf(B)).toBe("review");
    expect(stepOf(C)).toBe("ci");
    const steps = byStep(all, defaultSort);
    expect(steps.map((s) => [s.name, numbers(s.tickets)])).toEqual([
      ["Run", ["o/a#3"]],
      ["Review", ["o/b#1"]],
      ["CI", ["o/a#1"]],
    ]);
  });

  it("sorts within a step", () => {
    const D = ticket("o/c", 9, 5, { spendUsd: 9 });
    const E = ticket("o/c", 2, 90, { spendUsd: 2 });
    const run = byStep([A, D, E], { by: "spend", dir: "asc" })[0]!;
    expect(numbers(run.tickets)).toEqual(["o/c#2", "o/a#3", "o/c#9"]);
  });
});

describe("what is kept in the browser", () => {
  it("reads what was written, a part at a time, and anything unsound as the default", () => {
    const kept = parsePreferences(JSON.stringify({ needs: { folded: true, sort: { by: "spend", dir: "asc" }, grouped: true }, flight: { folded: "yes", sort: { by: "mood", dir: "up" } } }));
    expect(kept["needs"]).toEqual({ folded: true, sort: { by: "spend", dir: "asc" }, grouped: true });
    expect(kept["flight"]).toEqual({ folded: false, sort: defaultSort, grouped: false });
    expect(kept["shipped"]).toEqual(defaults["shipped"]);
    for (const text of [null, "", "{", "[]", "7", "null"]) expect(parsePreferences(text)).toEqual(defaults);
  });
});

describe("the board's sections", () => {
  const board = (tickets = all) => render(<BoardPage client={fakeClient({ tickets: async () => tickets })} />);
  const rowNames = (section: HTMLElement) => within(section).getAllByRole("row").filter((r) => r.classList.contains("row")).map((r) => within(r).getAllByRole("link")[0]!.textContent);

  it("rolls up from its heading and opens again, by keyboard, still showing its count", async () => {
    const user = userEvent.setup();
    board();
    const section = await screen.findByRole("region", { name: /In flight/ });
    const fold = within(section).getByRole("button", { name: /In flight/ });

    expect(fold).toHaveAttribute("aria-expanded", "true");
    expect(within(section).getByRole("table")).toBeVisible();
    fold.focus();
    await user.keyboard("{Enter}");
    expect(fold).toHaveAttribute("aria-expanded", "false");
    expect(within(section).queryByRole("table")).toBeNull();
    expect(section).toHaveTextContent("3");
    await user.keyboard(" ");
    expect(fold).toHaveAttribute("aria-expanded", "true");
    expect(within(section).getByRole("table")).toBeVisible();
  });

  it("stays rolled up after the page is shown again", async () => {
    const user = userEvent.setup();
    const { unmount } = board();
    await user.click(await screen.findByRole("button", { name: /In flight/ }));
    unmount();

    board();
    const fold = await screen.findByRole("button", { name: /In flight/ });
    expect(fold).toHaveAttribute("aria-expanded", "false");
  });

  it("fails the check when the roll-up is not kept", async () => {
    const user = userEvent.setup();
    const stays = async () => {
      const { unmount } = board();
      await user.click(await screen.findByRole("button", { name: /In flight/ }));
      unmount();
      board();
      return (await screen.findByRole("button", { name: /In flight/ })).getAttribute("aria-expanded") === "false";
    };
    expect(await stays()).toBe(true);
    window.localStorage.clear();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => undefined);
    expect(await stays()).toBe(false);
    vi.restoreAllMocks();
  });

  it("sorts by each column, both ways, and says which way in aria-sort", async () => {
    const user = userEvent.setup();
    board();
    const section = await screen.findByRole("region", { name: /In flight/ });
    const header = (name: string) => within(section).getByRole("columnheader", { name: new RegExp(name) });

    expect(header("Last change")).toHaveAttribute("aria-sort", "descending");
    expect(header("Ticket")).toHaveAttribute("aria-sort", "none");
    expect(rowNames(section)).toEqual(["o/a#3", "o/a#1", "o/b#1"]);

    await user.click(within(header("Ticket")).getByRole("button"));
    expect(header("Ticket")).toHaveAttribute("aria-sort", "ascending");
    expect(header("Last change")).toHaveAttribute("aria-sort", "none");
    expect(rowNames(section)).toEqual(["o/a#1", "o/a#3", "o/b#1"]);

    await user.click(within(header("Ticket")).getByRole("button"));
    expect(header("Ticket")).toHaveAttribute("aria-sort", "descending");
    expect(rowNames(section)).toEqual(["o/b#1", "o/a#3", "o/a#1"]);

    await user.click(within(header("Spend")).getByRole("button"));
    expect(header("Spend")).toHaveAttribute("aria-sort", "descending");
    expect(rowNames(section)).toEqual(["o/a#3", "o/a#1", "o/b#1"]);

    await user.click(within(header("Pull request")).getByRole("button"));
    expect(rowNames(section)).toEqual(["o/a#1", "o/b#1", "o/a#3"]);
    await user.click(within(header("Step")).getByRole("button", { name: /^Step/ }));
    expect(rowNames(section)).toEqual(["o/a#3", "o/b#1", "o/a#1"]);
  });

  it("keeps the sort after the page is shown again", async () => {
    const user = userEvent.setup();
    const { unmount } = board();
    const section = await screen.findByRole("region", { name: /In flight/ });
    await user.click(within(within(section).getByRole("columnheader", { name: /Spend/ })).getByRole("button"));
    unmount();

    board();
    const again = await screen.findByRole("region", { name: /In flight/ });
    expect(within(again).getByRole("columnheader", { name: /Spend/ })).toHaveAttribute("aria-sort", "descending");
  });

  it("groups the rows by step, with a count for each in step order, and sorts within a group, switched on and off", async () => {
    const user = userEvent.setup();
    const D = ticket("o/c", 9, 5, { spendUsd: 9 });
    board([...all, D]);
    const section = await screen.findByRole("region", { name: /In flight/ });
    const toggle = within(section).getByRole("button", { name: "Group by step" });

    expect(toggle).toHaveAttribute("aria-pressed", "false");
    await user.click(toggle);
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    const heads = [...section.querySelectorAll(".step-head")].map((h) => h.textContent?.replace(/\s+/g, " ").trim());
    expect(heads).toEqual(["Run 2", "Review 1", "CI 1"]);
    const run = section.querySelectorAll(".step-group")[0] as HTMLElement;
    expect(rowNames(run)).toEqual(["o/c#9", "o/a#3"]);

    await user.click(within(within(section).getByRole("columnheader", { name: /Spend/ })).getByRole("button"));
    expect(rowNames(section.querySelectorAll(".step-group")[0] as HTMLElement)).toEqual(["o/c#9", "o/a#3"]);
    await user.click(within(within(section).getByRole("columnheader", { name: /Spend/ })).getByRole("button"));
    expect(rowNames(section.querySelectorAll(".step-group")[0] as HTMLElement)).toEqual(["o/a#3", "o/c#9"]);

    await user.click(toggle);
    expect(section.querySelectorAll(".step-head")).toHaveLength(0);
  });

  it("keeps grouping after the page is shown again, and a section's own choices apart from another's", async () => {
    const user = userEvent.setup();
    const asking = { ...A, number: 8, title: "o/a#8", needs: { kind: "question" as const, text: "Which?" } };
    const { unmount } = board([...all, asking]);
    const flight = await screen.findByRole("region", { name: /In flight/ });
    await user.click(within(flight).getByRole("button", { name: "Group by step" }));
    unmount();

    board([...all, asking]);
    expect(within(await screen.findByRole("region", { name: /In flight/ })).getByRole("button", { name: "Group by step" })).toHaveAttribute("aria-pressed", "true");
    expect(within(screen.getByRole("region", { name: /Needs you/ })).getByRole("button", { name: "Group by step" })).toHaveAttribute("aria-pressed", "false");
  });

  it("still shows the board, as by default, in a browser that refuses its storage", async () => {
    const user = userEvent.setup();
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("refused", "SecurityError");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("refused", "QuotaExceededError");
    });
    board();

    const section = await screen.findByRole("region", { name: /In flight/ });
    expect(rowNames(section)).toEqual(["o/a#3", "o/a#1", "o/b#1"]);
    await user.click(within(section).getByRole("button", { name: /In flight/ }));
    expect(within(section).queryByRole("table")).toBeNull();
    vi.restoreAllMocks();
  });

  it("is written under one key, as the section ids and their choices", async () => {
    const user = userEvent.setup();
    board();
    await user.click(await screen.findByRole("button", { name: /In flight/ }));
    const kept = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? "null") as Record<string, unknown>;
    expect(kept["flight"]).toEqual({ folded: true, sort: defaultSort, grouped: false });
  });
});
