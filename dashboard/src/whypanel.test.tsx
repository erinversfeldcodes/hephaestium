import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { AttemptDiff, TicketTrace, TraceSpan } from "./api";
import { attemptDiff, fakeClient, trace } from "./fixtures";
import { causeWords, categoryWords, runsOf } from "./tracewords";
import { TicketDetailPage } from "./views/TicketDetailPage";

function page(over: Parameters<typeof fakeClient>[0] = {}) {
  render(<TicketDetailPage client={fakeClient(over)} repository="erinversfeldcodes/gazebolang" number={12} />);
}

const panel = async () => within(await screen.findByRole("region", { name: "Why" }));

const span = (id: string, attributes: TraceSpan["attributes"], children: readonly TraceSpan[] = []): TraceSpan => ({
  id,
  parentId: null,
  name: id,
  kind: "run",
  start: "2026-11-20T10:00:00Z",
  end: "2026-11-20T10:05:00Z",
  status: "unset",
  statusMessage: null,
  attributes,
  children,
});

describe("the words of a cause", () => {
  it("says what started a run from what the trace recorded of it", () => {
    expect(causeWords(span("a", { "heph.cause.kind": "approved", "heph.cause.approved_by": "octocat" }))).toBe("approved by octocat");
    expect(causeWords(span("a", { "heph.cause.kind": "review_blocked", "heph.cause.lens": "elixir", "heph.cause.findings": 2 }))).toBe(
      "2 blocking findings from the elixir lens",
    );
    expect(causeWords(span("a", { "heph.cause.kind": "gate_failed", "heph.cause.gate": "test" }))).toBe("the gate test failed");
    expect(causeWords(span("a", { "heph.cause.kind": "checks_failed", "heph.cause.checks": ["ci", "lint"] }))).toBe("the checks failed: ci, lint");
    expect(causeWords(span("a", { "heph.cause.kind": "base_moved" }))).toBe("the base branch moved");
    expect(causeWords(span("a", { "heph.cause.kind": "merged", "heph.cause.pull_request": 7 }))).toBe("pull request 7 merged");
    expect(causeWords(span("a", { "heph.cause.kind": "unknown" }))).toBe("not recorded when it was made");
    expect(causeWords(span("a", {}))).toBe("not recorded when it was made");
  });

  it("names every category a diagnosis can have, in words, and not one else as itself", () => {
    for (const category of ["human_input", "timed_out", "gate_failed", "base_moved", "runtime_failure", "review_blocked", "checks_failed", "none", "unknown"]) {
      expect(categoryWords(category)).not.toContain("_");
    }
    expect(categoryWords("gate_failed")).toBe("A gate failed");
  });

  it("finds the runs of a trace in the order they started", () => {
    const late = { ...span("late", {}), start: "2026-11-20T11:00:00Z" };
    const root: TraceSpan = { ...span("root", {}, [late, span("early", {})]), kind: "ticket" };
    expect(runsOf({ ...trace, root }).map((r) => r.id)).toEqual(["early", "late"]);
  });
});

describe("the why panel on the ticket page", () => {
  it("says what the diagnosis is, in words, and the spans it rests on", async () => {
    page();

    const list = await panel();
    expect(await list.findByText("Nothing went wrong")).toBeInTheDocument();
    expect(list.getByText(trace.diagnosis.said)).toBeInTheDocument();
    const cited = list.getByRole("list", { name: "The spans it rests on" });
    expect(within(cited).getByText(trace.diagnosis.cites[0]!.name)).toBeInTheDocument();
    expect(within(cited).getByText(trace.diagnosis.cites[0]!.id)).toBeInTheDocument();
  });

  it("says what started each run", async () => {
    page();

    const list = await panel();
    const started = await list.findByRole("list", { name: "What started each run" });
    const items = within(started).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent("implementation");
    expect(items[0]).toHaveTextContent("approved by octocat");
    expect(items[1]).toHaveTextContent("review");
    expect(items[1]).toHaveTextContent("the change of the run before it was ready to read");
  });

  it("says what the control plane keeps no record of, so a missing span is not read as nothing happening", async () => {
    page();

    const list = await panel();
    await list.findByText("Nothing went wrong");
    await userEvent.click(list.getByText("What is not in the trace"));
    expect(list.getByText(trace.notRecorded[0]!)).toBeVisible();
  });

  it("compares two attempts when they are asked for, and shows each side of what differed and what was the same", async () => {
    const compare = vi.fn(async (): Promise<AttemptDiff> => attemptDiff);
    page({ attemptDiff: compare });

    const list = await panel();
    await list.findByText("Nothing went wrong");
    await userEvent.click(list.getByRole("button", { name: "Compare" }));

    expect(compare).toHaveBeenCalledWith("erinversfeldcodes/gazebolang", 12, "w-1", "w-2");
    const differences = await list.findByRole("list", { name: "What differed" });
    const state = within(differences).getByText("How it ended").closest("li") as HTMLElement;
    expect(state).toHaveTextContent("completed");
    expect(state).toHaveTextContent("running");
    expect(list.getByText(/The same in both: /)).toHaveTextContent("The ticket's text, as a hash");
  });

  it("compares the two that are chosen, from the keyboard, and not the two it began with", async () => {
    const compare = vi.fn(async (): Promise<AttemptDiff> => attemptDiff);
    page({ attemptDiff: compare });

    const list = await panel();
    await list.findByText("Nothing went wrong");
    await userEvent.selectOptions(list.getByLabelText("First attempt"), "w-2");
    await userEvent.selectOptions(list.getByLabelText("Second attempt"), "w-1");
    await userEvent.click(list.getByRole("button", { name: "Compare" }));

    expect(compare).toHaveBeenCalledWith("erinversfeldcodes/gazebolang", 12, "w-2", "w-1");
  });

  it("says plainly when two attempts differ in nothing recorded", async () => {
    page({ attemptDiff: async () => ({ ...attemptDiff, differences: [] }) });

    const list = await panel();
    await list.findByText("Nothing went wrong");
    await userEvent.click(list.getByRole("button", { name: "Compare" }));

    expect(await list.findByText("Nothing that was recorded differs between them.")).toBeInTheDocument();
  });

  it("says when the comparison could not be read, and keeps what it has", async () => {
    page({
      attemptDiff: async () => {
        throw new Error("no");
      },
    });

    const list = await panel();
    await list.findByText("Nothing went wrong");
    await userEvent.click(list.getByRole("button", { name: "Compare" }));

    expect(await list.findByText(/could not be read/)).toBeInTheDocument();
    expect(list.getByText("Nothing went wrong")).toBeInTheDocument();
  });

  it("offers no comparison for a ticket that has had one run", async () => {
    const first = { ...trace.root.children[0]!.children[0]!, children: [] };
    const one: TicketTrace = { ...trace, root: { ...trace.root, children: [{ ...trace.root.children[0]!, children: [first] }] } };
    page({ trace: async () => one });

    const list = await panel();
    await list.findByText("Nothing went wrong");
    expect(list.queryByRole("button", { name: "Compare" })).toBeNull();
  });
});
