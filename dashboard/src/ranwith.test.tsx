import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { Provenance, Run } from "./api";
import { detail, fakeClient, noSpend, unknownProvenance } from "./fixtures";
import { ranWith } from "./ranwith";
import { TicketDetailPage } from "./views/TicketDetailPage";

const executor = (tag: string | null, build: string | null, skills: string[] = ["baseline"]): Provenance["executor"] => ({
  known: true,
  athenaeumTag: tag,
  athenaeumCommit: "a".repeat(40),
  commit: build,
  skills,
  lenses: [],
});
const ranUnder = (tag: string | null, build: string | null, skills?: string[]): Provenance => ({
  controlPlane: { known: true, commit: "1234567890", athenaeumRef: tag },
  executor: executor(tag, build, skills),
});

function run(id: string, kind: string, provenance: Provenance, over: Partial<Run> = {}): Run {
  return { id, kind, state: "completed", approvedBy: "octocat", createdAt: "2026-11-19T09:00:00Z", startedAt: "2026-11-19T09:01:00Z", finishedAt: "2026-11-19T09:30:00Z", trigger: null, pushed: null, branch: null, failedGate: null, spend: noSpend, provenance, ...over };
}

const same = [
  run("a", "implementation", ranUnder("v0.26.1", "8c772bfabc")),
  run("b", "review", ranUnder("v0.26.1", "8c772bfabc", ["review"]), { lens: "security" }),
  run("c", "completeness", ranUnder("v0.26.1", "8c772bfabc", ["ticket-completeness"])),
];
// The release moved while the ticket was running: the first run ran under the old one.
const moved = [run("a", "implementation", ranUnder("v0.26.0", "8c772bf")), ...same.slice(1)];

describe("what ran each step", () => {
  it("says so when the same release and build ran every step, and marks no row", () => {
    const ran = ranWith(same);
    expect(ran.line).toBe("The same release and build ran every step of this ticket.");
    expect(ran.rows.every((r) => !r.releaseDiffers && !r.buildDiffers)).toBe(true);
    expect([ran.release, ran.executorBuild, ran.planeBuild, ran.moved]).toEqual(["v0.26.1", "8c772bf", "1234567", false]);
  });

  it("says which changed when the release moved, and marks the rows that differ from the latest", () => {
    const ran = ranWith(moved);
    expect(ran.line).toBe("The Athenaeum release changed while the ticket was running: v0.26.0, then v0.26.1.");
    expect(ran.rows.map((r) => r.releaseDiffers)).toEqual([true, false, false]);
    expect(ran.rows.map((r) => r.buildDiffers)).toEqual([false, false, false]);
    expect(ran.moved).toBe(true);
  });

  it("says the build changed when it did", () => {
    expect(ranWith([run("a", "implementation", ranUnder("v1", "aaaaaaa")), run("b", "revision", ranUnder("v1", "bbbbbbb"))]).line).toBe(
      "The heph build changed while the ticket was running: aaaaaaa, then bbbbbbb.",
    );
  });

  it("shows a step with nothing recorded as unknown, and does not mark it as differing", () => {
    const ran = ranWith([run("a", "implementation", unknownProvenance), ...same.slice(1)]);
    expect(ran.rows[0]).toMatchObject({ release: null, build: null, skills: null, releaseDiffers: false, buildDiffers: false });
    expect(ran.line).toBe("The same release and build ran every step of this ticket. 1 step did not record what ran it.");
  });

  it("says what a ticket none of whose steps recorded it reads as, and why", () => {
    expect(ranWith([run("a", "implementation", unknownProvenance), run("b", "review", unknownProvenance)]).line).toBe(
      "Nothing recorded what ran these steps, so each reads unknown. It is never filled in from today's setting.",
    );
  });

  it("tells a step with no skill recorded from a step that is not known at all", () => {
    const ran = ranWith([run("a", "implementation", ranUnder("v1", "aaaaaaa", [])), run("b", "review", unknownProvenance)]);
    expect(ran.rows.map((r) => r.skills)).toEqual([[], null]);
  });

  // A check is trusted once it is seen to fail on a planted violation.
  const neverToday = (rows: readonly { release: string | null }[]) => rows[1]!.release === null;
  it("fails the check when today's release is shown for a step that has none", () => {
    const rows = ranWith([run("a", "implementation", ranUnder("v0.26.1", "8c772bf")), run("b", "review", unknownProvenance)]).rows;
    expect(neverToday(rows)).toBe(true);
    expect(neverToday(rows.map((r) => ({ release: r.release ?? "v0.26.1" })))).toBe(false);
  });
});

describe("the panel What ran it", () => {
  const page = (workloads: Run[]) =>
    render(<TicketDetailPage client={fakeClient({ ticket: async () => ({ ...detail, workloads }) })} repository="erinversfeldcodes/gazebolang" number={12} />);

  it("shows the release and builds at the top, and a row for each step with its skills, lens, release and build", async () => {
    page(same);
    const panel = await screen.findByRole("region", { name: "What ran it" });

    expect(panel).toHaveTextContent("The same release and build ran every step of this ticket.");
    const cells = panel.querySelector(".vers")!;
    expect(cells).toHaveTextContent("Athenaeum");
    expect(cells).toHaveTextContent("v0.26.1");
    expect(cells).toHaveTextContent("heph executor");
    expect(cells).toHaveTextContent("worker: unknown");
    const rows = within(within(panel).getByRole("table", { name: "What ran each step" })).getAllByRole("row").slice(1);
    expect(rows.map((r) => r.textContent)).toEqual([
      "Implementationbaselinev0.26.18c772bf",
      "Review · securityreview lens securityv0.26.18c772bf",
      "Judgingticket-completenessv0.26.18c772bf",
    ]);
  });

  it("marks the rows that ran under another release, in words and not only in colour", async () => {
    page(moved);
    const panel = await screen.findByRole("region", { name: "What ran it" });
    expect(panel).toHaveTextContent("The Athenaeum release changed while the ticket was running: v0.26.0, then v0.26.1.");
    const rows = within(panel).getAllByRole("row").slice(1);
    expect(rows[0]).toHaveTextContent("v0.26.0 differs");
    expect(rows[1]).not.toHaveTextContent("differs");
    expect(rows[0]!.querySelector("td.diff")).not.toBeNull();
  });

  it("shows unknown for every step of a ticket kept before it was recorded", async () => {
    page([run("a", "implementation", unknownProvenance), run("b", "review", unknownProvenance, { lens: "spec" })]);
    const panel = await screen.findByRole("region", { name: "What ran it" });
    const rows = within(panel).getAllByRole("row").slice(1);
    expect(rows.map((r) => r.textContent)).toEqual(["Implementationunknownunknownunknown", "Review · specunknownunknownunknown"]);
    expect(panel).toHaveTextContent("Nothing recorded what ran these steps");
  });

  it("says none recorded for a known step with no skill, apart from unknown", async () => {
    page([run("a", "implementation", ranUnder("v1", "aaaaaaa", []))]);
    const panel = await screen.findByRole("region", { name: "What ran it" });
    expect(within(panel).getAllByRole("row")[1]).toHaveTextContent("none recorded");
  });
});
