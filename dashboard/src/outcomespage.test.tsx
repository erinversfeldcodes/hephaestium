import { render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ApiError, createClient, type Client } from "./api";
import { respond as respondWith } from "./test-helpers";
import { fakeClient, outcomes } from "./fixtures";
import { oneDecimal } from "./format";
import { judgedWords, mean, rateWords, sample, sizeWords } from "./outcomes";
import { outcomesPath, parseRoute } from "./route";
import { OutcomesPage } from "./views/OutcomesPage";
import { wireOutcomes } from "../browser/wire";

const page = (over: Parameters<typeof fakeClient>[0] = {}, props: { group?: "skill" | "lens" | "release" | "model"; changeSize?: "small" | null; ticketSize?: "epic" | null } = {}) =>
  render(<OutcomesPage client={fakeClient(over)} group={props.group ?? "skill"} changeSize={props.changeSize ?? null} ticketSize={props.ticketSize ?? null} />);

describe("saying a measure with its sample", () => {
  it("never gives a mean without how many it is known for and how many it is not", () => {
    expect(sample({ known: 12, unknown: 2, mean: 1.5, median: 1 })).toBe("of 12 known, 2 unknown");
    expect(mean({ known: 0, unknown: 5, mean: null, median: null }, oneDecimal)).toBe("-");
    expect(mean({ known: 3, unknown: 0, mean: 1.25, median: 1 }, oneDecimal)).toBe("1.3");
  });

  it("says a share as a whole percentage and none where nothing was decided", () => {
    expect([0.8, 0.857, 0, null].map(rateWords)).toEqual(["80%", "86%", "0%", "-"]);
  });

  it("says the sizes in the order of the bands, with the unknown counted", () => {
    expect(sizeWords({ small: 5, medium: 4, unknown: 2 }, ["small", "medium", "large", "unknown"])).toBe("small 5, medium 4, large 0, unknown 2");
  });

  it("says how many were judged after the merge and how many not yet", () => {
    expect(judgedWords(outcomes.groups[0]!)).toBe("7 judged, 1 not yet");
  });
});

describe("the outcomes route", () => {
  it("reads the grouping and the sizes from the address, and starts from skill and every size where it says nothing or something wrong", () => {
    expect(parseRoute("/outcomes", "")).toEqual({ page: "outcomes", group: "skill", changeSize: null, ticketSize: null });
    expect(parseRoute("/outcomes", "?group=model&change=small&ticket=epic")).toEqual({ page: "outcomes", group: "model", changeSize: "small", ticketSize: "epic" });
    expect(parseRoute("/outcomes", "?group=colour&change=huge&ticket=x")).toEqual({ page: "outcomes", group: "skill", changeSize: null, ticketSize: null });
    expect(parseRoute("/outcomes/x", "")).toEqual({ page: "not-found" });
  });

  it("writes the addresses it reads", () => {
    const path = outcomesPath("lens", "large", null);
    const [pathname, search] = path.split("?");
    expect(parseRoute(pathname!, `?${search}`)).toEqual({ page: "outcomes", group: "lens", changeSize: "large", ticketSize: null });
  });
});

describe("the client's read of the outcomes", () => {
  const respond = (body: unknown) => respondWith(200, body);

  it("asks for the grouping, the days and the sizes, and reads the report", async () => {
    const fetcher = respond(wireOutcomes({ ...outcomes, changeSize: "small" }));
    const got = await createClient(fetcher).outcomes("skill", 28, { changeSize: "small", ticketSize: null });

    expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/outcomes?group=skill&days=28&change_size=small");
    expect(got.changeSize).toBe("small");
    expect(got.groups.map((g) => g.name)).toEqual(["tdd", "refactor", "unknown"]);
  });

  it("raises on a stat with no count of what is unknown", async () => {
    const wire = wireOutcomes(outcomes) as { all: Record<string, unknown> };
    const bad = { ...wire, all: { ...wire.all, cost_usd: { known: 3, mean: 1, median: 1 } } };
    await expect(createClient(respond(bad)).outcomes("skill", 28, { changeSize: null, ticketSize: null })).rejects.toBeInstanceOf(ApiError);
  });
});

describe("the outcomes page", () => {
  it("asks for the report of the grouping and sizes it was given, once", async () => {
    const outcomesOf = vi.fn<Client["outcomes"]>(async () => outcomes);
    page({ outcomes: outcomesOf }, { group: "model", changeSize: "small", ticketSize: "epic" });
    await screen.findByRole("table", { name: "Outcomes by skill" });
    expect(outcomesOf).toHaveBeenCalledExactlyOnceWith("model", 28, { changeSize: "small", ticketSize: "epic" });
  });

  it("shows a row for all tickets and one for each skill, with the sample size of each", async () => {
    page();
    const table = await screen.findByRole("table", { name: "Outcomes by skill" });
    const rows = within(table).getAllByRole("row").slice(1);

    expect(rows.map((row) => within(row).getAllByRole("rowheader")[0]!.textContent)).toEqual(["All tickets", "tdd", "refactor", "unknown"]);
    expect(within(rows[1]!).getAllByRole("cell")[0]).toHaveTextContent("14");
    expect(screen.getByText(/Tickets first run in the last 28 days: 21/)).toBeInTheDocument();
  });

  it("puts what is known and what is not beside every mean, and a dash where none is known", async () => {
    page();
    const table = await screen.findByRole("table", { name: "Outcomes by skill" });
    const refactor = within(table).getByRole("row", { name: /^refactor/ });

    // Nothing was known of its cost: the figure is a dash and the unknowns are said.
    expect(within(refactor).getAllByRole("cell")[4]).toHaveTextContent("-of 0 known, 5 unknown");
    // A sample that is mostly known says how many are not.
    const tdd = within(table).getByRole("row", { name: /^tdd/ });
    expect(within(tdd).getAllByRole("cell")[4]).toHaveTextContent("$3.25of 13 known, 1 unknown");
  });

  it("says delivery as a rate over what was decided, with the open ones counted apart", async () => {
    page();
    const table = await screen.findByRole("table", { name: "Outcomes by skill" });
    const tdd = within(table).getByRole("row", { name: /^tdd/ });
    expect(within(tdd).getAllByRole("cell")[1]).toHaveTextContent("80%8 delivered, 2 not, 4 open");
    const refactor = within(table).getByRole("row", { name: /^refactor/ });
    expect(within(refactor).getAllByRole("cell")[1]).toHaveTextContent("-0 delivered, 0 not, 5 open");
  });

  it("shows how the change sizes and the ticket sizes are spread in each row, so that like is seen to be compared with like", async () => {
    page();
    const table = await screen.findByRole("table", { name: "Outcomes by skill" });
    const tdd = within(table).getByRole("row", { name: /^tdd/ });
    const cells = within(tdd).getAllByRole("cell");
    expect(cells[7]).toHaveTextContent("small 5, medium 4, large 1, unknown 4");
    expect(cells[8]).toHaveTextContent("small 6, medium 3, large 0, epic 1, unknown 4");
  });

  it("says for each row how many of the tickets known had a later fix, what kind, and how many are not known", async () => {
    page();
    const table = await screen.findByRole("table", { name: "Outcomes by skill" });
    expect(within(table).getByRole("columnheader", { name: "Later fixes" })).toBeInTheDocument();
    const later = (name: RegExp) => within(within(table).getByRole("row", { name })).getAllByRole("cell").at(-2)!;
    expect(later(/^tdd/)).toHaveTextContent("3 of 12 known had one1 revert, 2 follow-up tickets, 1 fix by a person2 unknown");
    expect(later(/^unknown/)).toHaveTextContent("3 of 12 known had one");
  });

  it("never reads an unknown figure as none: a row with no ticket known says so, and counts what is unknown", async () => {
    page();
    const table = await screen.findByRole("table", { name: "Outcomes by skill" });
    const cell = within(within(table).getByRole("row", { name: /^refactor/ })).getAllByRole("cell").at(-2)!;
    expect(cell).toHaveTextContent("none known5 unknown");
    expect(cell).not.toHaveTextContent("0 of");
    expect(cell).not.toHaveTextContent("revert");
  });

  it("says of each row the state of the base its tickets merged onto, an unknown base as unknown, and how many it left out for a red one", async () => {
    page();
    const table = await screen.findByRole("table", { name: "Outcomes by skill" });
    expect(within(table).getByRole("columnheader", { name: "Base checks" })).toBeInTheDocument();
    const base = (name: RegExp) => within(within(table).getByRole("row", { name })).getAllByRole("cell").at(-1)!;
    expect(base(/^tdd/)).toHaveTextContent("10 green, 1 red, 3 unknown1 left out for a red base");
    expect(base(/^refactor/)).toHaveTextContent("0 green, 0 red, 0 unknown0 left out for a red base");
    expect(within(within(table).getByRole("row", { name: /^tdd/ })).getAllByRole("cell").at(-2)).toHaveTextContent("1 left out for a red base");
  });

  it("says how many tickets the whole report left out for a red base, and that an unreadable base is shown as unknown", async () => {
    page();
    expect(await screen.findByText(/left out of the comparison of later fixes/)).toHaveTextContent("1 ticket is left out");
    expect(screen.getByText(/could not be read is counted and shown as unknown/)).toBeInTheDocument();
  });

  it("reads the base state of a row and the count left out from the control plane's words", async () => {
    const wire = wireOutcomes({ ...outcomes, leftOutForRedBase: 4 }) as { left_out_for_red_base: number };
    expect(wire.left_out_for_red_base).toBe(4);
    const got = await createClient(respondWith(200, wire)).outcomes("skill", 28, { changeSize: null, ticketSize: null });
    expect(got.leftOutForRedBase).toBe(4);
    expect(got.all.baseChecks).toEqual(outcomes.all.baseChecks);
  });

  it("says which repositories are read for later fixes and for how long after a merge a person's commit counts", async () => {
    page();
    expect(await screen.findByText(/Later fixes are read for erinversfeldcodes\/gazebolang/)).toHaveTextContent("for 14 days after its merge");
    expect(screen.getByText(/any other repository is not read/)).toBeInTheDocument();
    expect(screen.queryByText(/not measured/)).toBeNull();
  });

  it("says plainly that later fixes are not read in any repository, and that every ticket's are unknown", async () => {
    page({ outcomes: async () => ({ ...outcomes, laterFixes: { status: "not_read", windowDays: 14, repositories: [] } }) });
    expect(await screen.findByText(/Later fixes are not read in any repository/)).toHaveTextContent("every ticket's are unknown");
  });

  it("reads the later fixes of a row, and the report's own status, from the control plane's words", async () => {
    const wire = wireOutcomes(outcomes) as { all: { later_fixes: unknown; base_checks: unknown }; later_fixes: unknown };
    expect(wire.all.later_fixes).toEqual({ known: 12, unknown: 2, left_out: 1, revert: 1, follow_up_ticket: 2, person_fix: 1, with_any: 3 });
    expect(wire.all.base_checks).toEqual({ green: 10, red: 1, unknown: 3, left_out: 1 });
    expect(wire.later_fixes).toEqual({ status: "measured", window_days: 14, repositories: ["erinversfeldcodes/gazebolang"] });
    const got = await createClient(respondWith(200, wire)).outcomes("skill", 28, { changeSize: null, ticketSize: null });
    expect(got.all.laterFixes).toEqual(outcomes.all.laterFixes);
    expect(got.laterFixes).toEqual(outcomes.laterFixes);
  });

  it("says what the bands are from what the control plane said", async () => {
    page();
    expect(await screen.findByText("small: fewer than 100 lines")).toBeInTheDocument();
    expect(screen.getByText("epic: the tracker records sub-issues under it, whatever its length")).toBeInTheDocument();
    expect(screen.getByText(/Change size is lines added plus lines deleted/)).toBeInTheDocument();
  });

  it("offers each grouping and each size as a link, and marks the one on show", async () => {
    page({}, { group: "lens", changeSize: "small", ticketSize: null });
    await screen.findByRole("table");

    const grouping = screen.getByRole("navigation", { name: "Compare by" });
    expect(within(grouping).getAllByRole("link").map((link) => link.textContent)).toEqual(["Skill", "Lens", "Release", "Model"]);
    expect(within(grouping).getByRole("link", { name: "Lens" })).toHaveAttribute("aria-current", "page");
    // A grouping keeps the sizes chosen.
    expect(within(grouping).getByRole("link", { name: "Model" })).toHaveAttribute("href", "/outcomes?group=model&change=small");

    const change = screen.getByRole("navigation", { name: "Change size" });
    expect(within(change).getByRole("link", { name: "small" })).toHaveAttribute("aria-current", "page");
    expect(within(change).getByRole("link", { name: "Any" })).toHaveAttribute("href", "/outcomes?group=lens");
    const ticket = screen.getByRole("navigation", { name: "Ticket size" });
    expect(within(ticket).getByRole("link", { name: "Any" })).toHaveAttribute("aria-current", "page");
    expect(within(ticket).getAllByRole("link").map((link) => link.textContent)).toEqual(["Any", "small", "medium", "large", "epic", "unknown"]);
  });

  it("says so, with the sizes it was narrowed to, when no ticket is in the window", async () => {
    page({ outcomes: async () => ({ ...outcomes, tickets: 0, groups: [], changeSize: "large", ticketSize: "epic" }) });
    expect(await screen.findByText("No ticket of change size large and ticket size epic was first run in the last 28 days.")).toBeInTheDocument();
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("says it could not be read when the control plane cannot be", async () => {
    page({
      outcomes: async () => {
        throw new ApiError(500, "no");
      },
    });
    expect(await screen.findByRole("alert")).toBeInTheDocument();
  });
});
