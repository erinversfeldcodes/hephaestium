import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { Gate, ReviewEffort, Run } from "./api";
import { detail, fakeClient, noSpend, unknownProvenance } from "./fixtures";
import { gateHistories, historyWords, lensRows, lensWords } from "./lenses";
import { TicketDetailPage } from "./views/TicketDetailPage";

function run(id: string, kind: string, state: string, over: Partial<Run> = {}): Run {
  return { id, kind, state, approvedBy: "octocat", createdAt: `2026-11-19T09:0${id.length}:00Z`, startedAt: null, finishedAt: null, trigger: null, pushed: null, branch: null, failedGate: null, worker: null, did: null, spend: noSpend, provenance: unknownProvenance, ...over };
}
const lens = (name: string, found: number, resolved: number) => ({ lens: name, reviews: 1, found, resolved, remaining: found - resolved, findings: [] });
const effort = (...lenses: ReviewEffort["lenses"]): ReviewEffort => ({ localRounds: 0, reviews: 2, revisions: 1, lenses });

describe("findings by lens", () => {
  it("is a row for each lens: one that found things says how many were fixed and how many are left, one that found nothing says none, one still reading says so", () => {
    const rows = lensRows(effort(lens("security", 4, 3), lens("spec", 0, 0), lens("system", 1, 0)), [
      run("a", "review", "completed", { lens: "security" }),
      run("b", "review", "completed", { lens: "spec" }),
      run("c", "review", "running", { lens: "system" }),
      run("d", "review", "queued", { lens: "elixir" }),
    ]);

    expect(rows.map((r) => [r.lens, r.state, lensWords(r)])).toEqual([
      ["elixir", "reading", "reading now"],
      ["security", "found", "3 fixed · 1 left"],
      ["spec", "none", "none"],
      ["system", "reading", "reading now · 0 fixed · 1 left"],
    ]);
  });

  it("is drawn with a bar of what was fixed and what is left, and the same in words and in a table", async () => {
    render(
      <TicketDetailPage
        client={fakeClient({
          reviewEffort: async () => effort(lens("security", 4, 3), lens("spec", 0, 0)),
          ticket: async () => ({ ...detail, workloads: [run("a", "review", "completed", { lens: "security" }), run("b", "review", "completed", { lens: "spec" }), run("c", "review", "running", { lens: "system" })] }),
        })}
        repository="erinversfeldcodes/gazebolang"
        number={12}
      />,
    );
    const panel = await screen.findByRole("region", { name: "Findings by lens" });
    const rows = within(within(panel).getByRole("list", { name: "Findings by lens, fixed and left" })).getAllByRole("listitem");

    expect(rows.map((r) => r.textContent)).toEqual(["security3 fixed · 1 left", "specnone", "systemreading now"]);
    const parts = (row: HTMLElement) => [...row.querySelectorAll("b")].map((b) => Math.round(parseFloat(b.style.width)));
    expect(parts(rows[0]!)).toEqual([75, 25]);
    expect(parts(rows[1]!)).toEqual([0, 0]);
    const table = within(panel).getByRole("table", { name: "Findings by lens" });
    expect(within(table).getAllByRole("row")[1]).toHaveTextContent("security431");
  });

  it("says when no lens has read the ticket", async () => {
    render(<TicketDetailPage client={fakeClient({ reviewEffort: async () => effort(), ticket: async () => ({ ...detail, workloads: [run("a", "implementation", "completed")] }) })} repository="erinversfeldcodes/gazebolang" number={12} />);
    expect(await screen.findByText("No lens has read this ticket yet.")).toBeInTheDocument();
  });
});

const gate = (name: string, outcome: string | null): Gate => ({ name, outcome, reason: null, ciCheck: null, durationMs: 1, exitCode: null, output: null, omittedLines: 0 });

describe("each gate across runs", () => {
  const runs = [run("a", "implementation", "failed"), run("bb", "revision", "completed"), run("ccc", "revision", "completed")];
  const kept = new Map<string, readonly Gate[]>([
    ["a", [gate("format-rust", "failed"), gate("test", "passed")]],
    ["bb", [gate("format-rust", "passed"), gate("test", "passed")]],
    ["ccc", [gate("format-rust", "passed"), gate("test", "passed"), gate("lint", null)]],
  ]);

  it("says a gate that went one way in every run, and one that changed, in the order of the runs", () => {
    const histories = gateHistories(runs, kept);
    expect(histories.map((h) => [h.name, historyWords(h)])).toEqual([
      ["format-rust", "failed (Implementation), then passed (Revision 1), then passed (Revision 2)"],
      ["test", "passed in all 3 runs"],
      ["lint", "not recorded in its only run"],
    ]);
  });

  it("is on the gates panel, under the chips for the latest run", async () => {
    render(
      <TicketDetailPage
        client={fakeClient({ ticket: async () => ({ ...detail, workloads: runs }), gates: async (id) => kept.get(id) ?? [] })}
        repository="erinversfeldcodes/gazebolang"
        number={12}
      />,
    );
    const panel = await screen.findByRole("region", { name: "Gates" });
    const history = await within(panel).findByRole("list", { name: "Each gate across runs" });
    expect(within(history).getAllByRole("listitem").map((li) => li.textContent)).toEqual([
      "format-rust failed (Implementation), then passed (Revision 1), then passed (Revision 2)",
      "test passed in all 3 runs",
      "lint not recorded in its only run",
    ]);
  });
});
