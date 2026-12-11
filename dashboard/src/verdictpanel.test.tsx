import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { OwedItem, Requirement, Verdict } from "./api";
import { VerdictPanel } from "./views/VerdictPanel";

const now = Date.parse("2026-11-22T10:40:00Z");

const requirement = (text: string, status: string, over: Partial<Requirement> = {}): Requirement => ({
  status,
  text,
  evidenceKind: "test",
  evidence: `${text.replaceAll(" ", "_")}_passes`,
  gap: null,
  settledBy: "evidence",
  writtenStatus: null,
  ...over,
});

const first: Verdict = {
  workload: "w-1",
  at: "2026-11-21T10:00:00Z",
  verdict: "owed",
  trigger: { kind: "merged", pullRequest: "58" },
  owed: [],
  couldNotCheck: [],
  writtenVerdict: null,
  changes: null,
  requirements: [
    requirement("A guard can be declared", "met"),
    requirement("A missing guard is reported with its line", "not_met", { gap: "No line number anywhere in the error.", evidence: "parser/guards.rs", evidenceKind: "code" }),
    requirement("Guards are checked in order", "not_met", { gap: "Guards ran in hash order.", evidence: "parser/guards.rs:41", evidenceKind: "code" }),
    requirement("Existing parsers are unchanged", "met", { evidenceKind: "observed", evidence: "suite passes on main" }),
  ],
};
const second: Verdict = {
  workload: "w-2",
  at: "2026-11-22T10:00:00Z",
  verdict: "owed",
  trigger: { kind: "scheduled" },
  owed: [],
  couldNotCheck: [],
  writtenVerdict: null,
  changes: [
    { text: "A guard can be declared", change: "unchanged_met" },
    { text: "A missing guard is reported with its line", change: "unchanged_unmet" },
    { text: "Guards are checked in order", change: "newly_met" },
    { text: "Existing parsers are unchanged", change: "unchanged_met" },
  ],
  requirements: [
    requirement("A guard can be declared", "met"),
    requirement("A missing guard is reported with its line", "not_met", { gap: "The error names the function but not the line.", evidence: "parser/guards.rs:88", evidenceKind: "code" }),
    requirement("Guards are checked in order", "met"),
    requirement("Existing parsers are unchanged", "met", { evidenceKind: "observed", evidence: "suite passes on main" }),
  ],
};

const show = (verdicts: readonly Verdict[]) => render(<VerdictPanel verdicts={verdicts} now={now} />);

describe("the verdict, calmly", () => {
  it("starts with a summary: a segment for each requirement and the count in words", () => {
    show([first, second]);
    const panel = screen.getByRole("region", { name: "Verdict" });

    expect(panel).toHaveTextContent("3 of 4 requirements met");
    expect(panel).toHaveTextContent("Judged 40 min ago, judged again on schedule");
    const segments = [...panel.querySelector(".vsum .seg")!.querySelectorAll("i")];
    expect(segments.map((s) => s.getAttribute("data-met"))).toEqual(["true", "false", "true", "true"]);
  });

  it("has a row for each requirement in the order written, the one not met opened to what was missing and what was looked at", () => {
    show([first, second]);
    const rows = [...document.querySelectorAll("#verdict > .rows > .vrow")] as HTMLElement[];

    expect(rows.map((r) => r.querySelector(".req")?.textContent)).toEqual([
      "A guard can be declared",
      "A missing guard is reported with its line",
      "Guards are checked in order",
      "Existing parsers are unchanged",
    ]);
    expect(rows.map((r) => r.getAttribute("data-met"))).toEqual(["true", "false", "true", "true"]);
    // The row that is met has its evidence at the edge, and no status word.
    expect(rows[0]).toHaveTextContent("test · A_guard_can_be_declared_passes");
    expect(rows[0]!.querySelector("dl")).toBeNull();
    // The one that is not met says what was missing and what was looked at.
    const unmet = rows[1]!;
    // Its edge holds the evidence, as a met row's does, and no status word: the mark names the status.
    expect(unmet.querySelector(".ev")).toHaveTextContent(/^code · parser\/guards\.rs:88/);
    expect(unmet.querySelector(".ev")).not.toHaveTextContent("not met");
    expect(within(unmet).getByText("Missing").nextElementSibling).toHaveTextContent("The error names the function but not the line.");
    expect(within(unmet).getByText("Looked at").nextElementSibling).toHaveTextContent("code · parser/guards.rs:88");
    expect(unmet.id).toBe("req-2");
    // Each mark says its meaning to assistive technology.
    expect(within(rows[0]!).getByRole("img", { name: "met" })).toBeInTheDocument();
    expect(within(unmet).getByRole("img", { name: "not met" })).toBeInTheDocument();
  });

  it("tags a requirement that became met since the verdict before as newly met", () => {
    show([first, second]);
    expect(document.querySelector("#req-3")).toHaveTextContent("newly met · test");
    expect(document.querySelector("#req-1")).not.toHaveTextContent("newly");
  });

  it("says no evidence found for a requirement with none", () => {
    show([{ ...second, changes: null, requirements: [requirement("Nothing backs it", "not_met", { evidenceKind: null, evidence: null })] }]);
    expect(within(document.querySelector("#req-1") as HTMLElement).getByText("Looked at").nextElementSibling).toHaveTextContent("no evidence found");
  });

  it("shows what an owed or cannot-judge requirement waits on, and on whom", () => {
    show([
      {
        ...second,
        requirements: [
          requirement("A day of soak", "owed", { gap: "Run the soak test once the deploy is a day old.", settledBy: "a person", evidenceKind: null, evidence: null }),
          requirement("The goal is a measurement", "cannot_judge", { gap: "Take the measurement.", settledBy: "time" }),
        ],
        changes: null,
      },
    ]);
    const [owed, cannot] = [...document.querySelectorAll(".vrow")] as [HTMLElement, HTMLElement];
    expect(owed.querySelector(".ev")).not.toHaveTextContent("owed");
    expect(within(owed).getByRole("img", { name: "owed" })).toBeInTheDocument();
    expect(within(owed!).getByText("Waits on").nextElementSibling).toHaveTextContent("a person");
    expect(within(owed!).getByText("Next").nextElementSibling).toHaveTextContent("Run the soak test once the deploy is a day old.");
    expect(within(cannot!).getByText("Waits on").nextElementSibling).toHaveTextContent("time");
    expect(cannot.querySelector(".ev")).toHaveTextContent("test · The_goal_is_a_measurement_passes");
    expect(within(cannot).getByRole("img", { name: "not checked" })).toHaveTextContent("?");
  });

  it("says a verdict that could not be judged could not be judged, what was out of reach, and counts nothing as not met", () => {
    show([
      {
        ...second,
        verdict: "cannot_judge",
        writtenVerdict: "not_met",
        couldNotCheck: ["GitHub: gh is not installed, so pull request 89 was not read"],
        changes: null,
        requirements: [
          requirement("The pins name the commit", "met", { evidenceKind: "observed", evidence: "git show" }),
          requirement("Its checks passed", "cannot_judge", { evidenceKind: null, evidence: null, writtenStatus: "not_met", gap: "Read the checks of pull request 89." }),
          requirement("The ticket closed by itself", "cannot_judge", { evidenceKind: null, evidence: null, writtenStatus: "not_met", gap: "Read the ticket." }),
          requirement("Only two files changed", "cannot_judge", { evidenceKind: null, evidence: null, writtenStatus: "not_met", gap: "Read the pull request." }),
        ],
      },
    ]);
    const panel = screen.getByRole("region", { name: "Verdict" });

    expect(panel).toHaveTextContent("1 met, 3 not checked");
    expect(panel).not.toHaveTextContent("0 of 4");
    expect(panel).not.toHaveTextContent(/\d not met/);
    expect(panel).toHaveTextContent("Could not be judged");
    expect(panel).toHaveTextContent("Out of reach: GitHub: gh is not installed, so pull request 89 was not read");
    expect(panel).toHaveTextContent("The judge wrote not met; it is read as could not be judged.");
    expect(screen.getAllByRole("img", { name: "not checked" })).toHaveLength(3);
  });

  describe("what is owed", () => {
    const soak: OwedItem = {
      what: "A day of soak with no errors",
      run: "make soak",
      when: "the deploy is a day old",
      settledBy: "no error in the logs for a day",
      arrival: "needs_action",
      actionDo: "Start the soak on the staging deploy",
      actionWho: "the maintainer",
    };
    const measure: OwedItem = { what: "The goal's latency measurement", run: "make measure", when: "after the next release", settledBy: "under 200ms at p95", arrival: "arrives", actionDo: null, actionWho: null };
    const owing = (owed: readonly OwedItem[]): Verdict => ({
      ...second,
      changes: null,
      owed,
      requirements: [requirement("A day of soak", "owed", { settledBy: "a person" }), requirement("The goal is a measurement", "cannot_judge", { settledBy: "time" })],
    });

    it("lists each item under the requirements: what it is, when it can be run, the command, what settles it", () => {
      show([owing([soak, measure])]);
      const list = screen.getByRole("list", { name: "What is owed" });
      const [first, other] = within(list).getAllByRole("listitem");

      expect(first).toHaveTextContent("A day of soak with no errors");
      expect(within(first!).getByText("When").nextElementSibling).toHaveTextContent("the deploy is a day old");
      expect(within(first!).getByText("Run").nextElementSibling).toHaveTextContent("make soak");
      expect(within(first!).getByText("Settled by").nextElementSibling).toHaveTextContent("no error in the logs for a day");
      expect(other).toHaveTextContent("The goal's latency measurement");
      // It is below the rows it explains.
      const rows = document.querySelector("#verdict > .rows")!;
      expect(rows.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    });

    it("says who does what for an item that needs an action, and that the others arrive of themselves", () => {
      show([owing([soak, measure])]);
      const [first, other] = within(screen.getByRole("list", { name: "What is owed" })).getAllByRole("listitem");

      expect(within(first!).getByText("Needs action").nextElementSibling).toHaveTextContent("Start the soak on the staging deploy, by the maintainer");
      expect(other).toHaveTextContent("Arrives of itself");
      expect(within(other!).queryByText("Needs action")).toBeNull();
    });

    it("has no list when nothing is owed", () => {
      show([owing([])]);
      expect(screen.queryByRole("list", { name: "What is owed" })).toBeNull();
    });

    it("says an item judged before it was recorded how it arrives is as it was written, without claiming either", () => {
      show([owing([{ ...measure, arrival: null }])]);
      const [item] = within(screen.getByRole("list", { name: "What is owed" })).getAllByRole("listitem");
      expect(item).not.toHaveTextContent("Arrives of itself");
      expect(item).not.toHaveTextContent("Needs action");
      expect(item).toHaveTextContent("under 200ms at p95");
    });

    it("is shown for an earlier verdict too, in its own folded place", async () => {
      const user = userEvent.setup();
      show([{ ...owing([soak]), workload: "w-0" }, owing([measure])]);
      await user.click(screen.getByText("Earlier verdicts (1)"));
      await user.click(document.querySelector("details.past > summary")!);
      const past = document.querySelector("details.past") as HTMLElement;
      expect(within(past).getByRole("list", { name: "What is owed" })).toHaveTextContent("A day of soak with no errors");
    });
  });

  it("folds earlier verdicts under one line, and each opens to its date, its trigger, its count and its rows", async () => {
    const user = userEvent.setup();
    show([first, second]);

    const earlier = screen.getByText("Earlier verdicts (1)").closest("details")!;
    expect(earlier).not.toHaveAttribute("open");
    await user.click(screen.getByText("Earlier verdicts (1)"));
    expect(earlier).toHaveAttribute("open");

    const past = earlier.querySelector("details.past")!;
    expect(past.querySelector("summary")).toHaveTextContent("after PR #58 merged");
    expect(past.querySelector("summary")).toHaveTextContent("2 of 4 met");
    expect(past.querySelector("summary .seg")!.querySelectorAll("i")).toHaveLength(4);
    expect(past).not.toHaveAttribute("open");
    await user.click(past.querySelector("summary")!);
    expect(past).toHaveAttribute("open");

    expect(within(past as HTMLElement).getByText("Since then: requirement 3 went from not met to met. Requirement 2 is still not met.")).toBeInTheDocument();
    const rows = [...past.querySelectorAll(".vrow")] as HTMLElement[];
    expect(rows).toHaveLength(4);
    // The same rows as the current verdict, tagged for what became of each, and not repeating the addresses.
    expect(rows[1]!.querySelector(".ev")).toHaveTextContent(/code · parser\/guards\.rs · still not met/);
    expect(rows[2]).toHaveTextContent("met in the latest");
    expect(rows[2]!.id).toBe("");
    expect(within(rows[2]!).getByText("Missing").nextElementSibling).toHaveTextContent("Guards ran in hash order.");
  });

  it("has no folded line for a ticket with one verdict", () => {
    show([second]);
    expect(screen.queryByText(/Earlier verdicts/)).toBeNull();
  });

  it("says a ticket with no verdict is judged after its pull request merges", () => {
    show([]);
    expect(screen.getByRole("region", { name: "Verdict" })).toHaveTextContent("A ticket is judged after its pull request merges.");
  });

  // A check is trusted once it is seen to fail on a planted violation.
  const tagsTheRightRow = (verdicts: readonly Verdict[]) => {
    const { unmount } = show(verdicts);
    const tagged = [...document.querySelectorAll("#verdict > .rows > .vrow")].map((r) => r.textContent?.includes("newly met") ?? false);
    unmount();
    return tagged.join();
  };

  it("fails the check when a change tag is put on the wrong requirement", () => {
    expect(tagsTheRightRow([first, second])).toBe("false,false,true,false");
    const wrong = { ...second, changes: second.changes!.map((c) => ({ ...c, change: c.text === "A guard can be declared" ? ("newly_met" as const) : c.change === "newly_met" ? ("unchanged_met" as const) : c.change })) };
    expect(tagsTheRightRow([first, wrong])).not.toBe("false,false,true,false");
  });

  it("keeps each requirement's row when a requirement is put before it, so that a row's own state is not handed to another", () => {
    const rowOf = (text: string) => screen.getByText(text).closest(".vrow");
    const view = render(<VerdictPanel verdicts={[second]} now={now} />);
    const kept = rowOf("Guards are checked in order");

    view.rerender(<VerdictPanel verdicts={[{ ...second, requirements: [requirement("A new requirement", "met"), ...second.requirements] }]} now={now} />);

    expect(rowOf("Guards are checked in order")).toBe(kept);
  });

  it("gives two requirements with the same words a row each", () => {
    show([{ ...second, requirements: [requirement("Same words", "met"), requirement("Same words", "not_met", { gap: "No." })] }]);
    expect(screen.getAllByText("Same words")).toHaveLength(2);
  });

  it("fails the check when the row that is not met is not opened", () => {
    const opened = () => document.querySelector(".vrow[data-met='false'] dl") !== null;
    const { unmount } = show([first, second]);
    expect(opened()).toBe(true);
    unmount();
    show([{ ...second, requirements: second.requirements.map((r) => ({ ...r, status: "met" })) }]);
    expect(opened()).toBe(false);
  });
});
