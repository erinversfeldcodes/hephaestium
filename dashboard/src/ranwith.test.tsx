import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { wireTicket } from "../browser/wire";
import { createClient, type Provenance, type Run } from "./api";
import { detail, fakeClient, noSpend, unknownProvenance } from "./fixtures";
import { ranWith } from "./ranwith";
import { TicketDetailPage } from "./views/TicketDetailPage";

const executor = (tag: string | null, build: string | null, skills: string[] = ["baseline"], commitTime: string | null = null): Extract<Provenance["executor"], { known: true }> => ({
  known: true,
  athenaeumTag: tag,
  athenaeumCommit: "a".repeat(40),
  commit: build,
  commitTime,
  skills,
  lenses: [],
  releaseUrl: tag === null ? null : `https://github.com/erinversfeldcodes/athenaeum/releases/tag/${tag}`,
  skillFiles: [],
});
const ranUnder = (tag: string | null, build: string | null, skills?: string[], times: { readonly plane?: string | null; readonly executor?: string | null } = {}): Provenance => ({
  controlPlane: { known: true, commit: "1234567890", commitTime: times.plane ?? null, athenaeumRef: tag },
  executor: executor(tag, build, skills, times.executor ?? null),
});

const now = Date.parse("2026-11-19T12:00:00Z");

function run(id: string, kind: string, provenance: Provenance, over: Partial<Run> = {}): Run {
  return { id, kind, state: "completed", approvedBy: "octocat", createdAt: "2026-11-19T09:00:00Z", startedAt: "2026-11-19T09:01:00Z", finishedAt: "2026-11-19T09:30:00Z", trigger: null, pushed: null, branch: null, failedGate: null, worker: null, did: null, spend: noSpend, provenance, ...over };
}

const same = [
  run("a", "implementation", ranUnder("v0.26.1", "8c772bfabc"), { worker: "mac-studio" }),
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

  it("names the skills a step was given with the short hash of each, how it was used, and where its text is", () => {
    const files: Extract<Provenance["executor"], { known: true }>["skillFiles"] = [
      { name: "tdd", sha256: "f00dfeed".repeat(8), use: "loaded", url: "https://github.com/o/athenaeum/blob/v1/skills/tdd/SKILL.md", judgement: null },
      { name: "review", sha256: null, use: "offered", url: null, judgement: null },
    ];
    const provenance: Provenance = { ...ranUnder("v1", "aaaaaaa", ["tdd", "baseline"]), executor: { ...executor("v1", "aaaaaaa", ["tdd", "baseline"]), skillFiles: files } };
    const [row] = ranWith([run("a", "implementation", provenance)]).rows;
    // The files first, then a skill only the run's own list names, which has no hash or page to say.
    expect(row!.skills).toEqual([
      { name: "tdd", hash: "f00dfee", use: "loaded", url: "https://github.com/o/athenaeum/blob/v1/skills/tdd/SKILL.md", judgement: null },
      { name: "review", hash: null, use: "offered", url: null, judgement: null },
      { name: "baseline", hash: null, use: null, url: null, judgement: null },
    ]);
  });

  it("says which worker ran each step, and leaves a step that has none unnamed", () => {
    const ran = ranWith(same);
    expect(ran.rows.map((r) => r.worker)).toEqual(["mac-studio", null, null]);
    expect(ran.workers).toEqual(["mac-studio"]);
  });

  it("gives the page of the latest release, and none when the release is not known", () => {
    expect(ranWith(moved).releaseUrl).toBe("https://github.com/erinversfeldcodes/athenaeum/releases/tag/v0.26.1");
    expect(ranWith([run("a", "implementation", unknownProvenance)]).releaseUrl).toBeNull();
  });

  it("gives the time of the commit each latest build was made from, from the run that ran that build", () => {
    const ran = ranWith([
      run("a", "implementation", ranUnder("v1", "aaaaaaa", [], { plane: "2026-11-18T10:00:00Z", executor: "2026-11-18T11:00:00Z" })),
      run("b", "revision", ranUnder("v1", "bbbbbbb", [], { plane: "2026-11-19T10:00:00Z", executor: "2026-11-19T11:00:00Z" })),
    ]);
    expect([ran.planeBuildTime, ran.executorBuildTime]).toEqual(["2026-11-19T10:00:00Z", "2026-11-19T11:00:00Z"]);
    expect(ranWith([run("a", "implementation", ranUnder("v1", "aaaaaaa", []))]).executorBuildTime).toBeNull();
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
    render(<TicketDetailPage client={fakeClient({ ticket: async () => ({ ...detail, workloads }) })} repository="erinversfeldcodes/gazebolang" number={12} now={now} />);

  it("shows the release and builds at the top, and a row for each step with its skills, lens, release and build", async () => {
    page(same);
    const panel = await screen.findByRole("region", { name: "What ran it" });

    expect(panel).toHaveTextContent("The same release and build ran every step of this ticket.");
    const cells = panel.querySelector(".vers")!;
    expect(cells).toHaveTextContent("Athenaeum");
    expect(cells).toHaveTextContent("v0.26.1");
    expect(cells).toHaveTextContent("heph executor");
    expect(cells).toHaveTextContent("worker: mac-studio");
    const rows = within(within(panel).getByRole("table", { name: "What ran each step" })).getAllByRole("row").slice(1);
    expect(rows.map((r) => r.textContent)).toEqual([
      "Implementationmac-studiobaselinev0.26.18c772bf",
      "Review · securitynot recordedreview lens securityv0.26.18c772bf",
      "Judgingnot recordedticket-completenessv0.26.18c772bf",
    ]);
  });

  it("links the release to its page", async () => {
    page(same);
    const panel = await screen.findByRole("region", { name: "What ran it" });
    expect(within(panel.querySelector(".vers") as HTMLElement).getByRole("link", { name: /v0.26.1/ })).toHaveAttribute(
      "href",
      "https://github.com/erinversfeldcodes/athenaeum/releases/tag/v0.26.1",
    );
  });

  it("shows each skill as a chip that links to its text, with the short hash and how it was used", async () => {
    const files = [
      { name: "tdd", sha256: "f00dfeed".repeat(8), use: "loaded" as const, url: "https://github.com/o/athenaeum/blob/v1/skills/tdd/SKILL.md", judgement: null },
      { name: "review", sha256: null, use: "offered" as const, url: null, judgement: null },
    ];
    const provenance: Provenance = { ...ranUnder("v1", "aaaaaaa", ["tdd", "review"]), executor: { ...executor("v1", "aaaaaaa", ["tdd", "review"]), skillFiles: files } };
    page([run("a", "implementation", provenance)]);
    const panel = await screen.findByRole("region", { name: "What ran it" });

    const chip = within(panel).getByRole("link", { name: /^tdd/ });
    expect(chip).toHaveAttribute("href", "https://github.com/o/athenaeum/blob/v1/skills/tdd/SKILL.md");
    expect(chip).toHaveTextContent("f00dfee · loaded");
    // A skill with no page is a chip that is not a link, and says only what it knows.
    expect(within(panel).queryByRole("link", { name: /^review/ })).toBeNull();
    expect(panel).toHaveTextContent("review offered");
  });

  it("says beside a skill what a model judged of whether it was followed, with the words it rests on, and nothing beside one that was not judged", async () => {
    const files = [
      { name: "tdd", sha256: "f00dfeed".repeat(8), use: "loaded" as const, url: null, judgement: { verdict: "followed" as const, evidence: "I wrote the failing test first." } },
      { name: "scope", sha256: null, use: "given" as const, url: null, judgement: { verdict: "not_followed" as const, evidence: "Tool call: Bash" } },
      { name: "baseline", sha256: null, use: "loaded" as const, url: null, judgement: { verdict: "unknown" as const, evidence: null } },
      { name: "review", sha256: null, use: "loaded" as const, url: null, judgement: null },
    ];
    const provenance: Provenance = { ...ranUnder("v1", "aaaaaaa", ["tdd"]), executor: { ...executor("v1", "aaaaaaa", ["tdd"]), skillFiles: files } };
    page([run("a", "implementation", provenance)]);
    const panel = await screen.findByRole("region", { name: "What ran it" });

    expect(panel).toHaveTextContent("A model judged it followed: \u201cI wrote the failing test first.\u201d.");
    expect(panel).toHaveTextContent("A model judged it not followed: \u201cTool call: Bash\u201d.");
    expect(panel).toHaveTextContent("A model judged it neither way. ");
    expect(panel.textContent?.match(/A model judged it/g)).toHaveLength(3);
  });

  it("says how long ago the commit of each build was made, with the exact time in a title, in the cell of that build", async () => {
    page([run("a", "implementation", ranUnder("v1", "aaaaaaa", [], { plane: "2026-11-19T10:00:00Z", executor: "2026-11-18T12:00:00Z" }))]);
    const panel = await screen.findByRole("region", { name: "What ran it" });
    const cell = (name: string) => within(panel.querySelector(".vers") as HTMLElement).getByText(name).parentElement as HTMLElement;

    expect(cell("heph control plane")).toHaveTextContent("built from a commit made 2 h ago");
    expect(within(cell("heph control plane")).getByText(/built from a commit made/)).toHaveAttribute("title", "2026-11-19T10:00:00Z");
    expect(cell("heph executor")).toHaveTextContent("built from a commit made yesterday");
    expect(within(cell("heph executor")).getByText(/built from a commit made/)).toHaveAttribute("title", "2026-11-18T12:00:00Z");
  });

  it("fails the check when one build's time is shown in the other's cell", async () => {
    page([run("a", "implementation", ranUnder("v1", "aaaaaaa", [], { plane: "2026-11-19T10:00:00Z", executor: "2026-11-18T12:00:00Z" }))]);
    const panel = await screen.findByRole("region", { name: "What ran it" });
    const cells = panel.querySelector(".vers") as HTMLElement;
    const timeIn = (name: string) => within(within(cells).getByText(name).parentElement as HTMLElement).getByText(/built from a commit made/).getAttribute("title");
    expect(timeIn("heph control plane")).not.toBe(timeIn("heph executor"));
    expect(timeIn("heph executor")).toBe("2026-11-18T12:00:00Z");
  });

  it("says plainly what is not recorded: the worker of a ticket none ran on, the build time, and the persona", async () => {
    page(same.map((r) => ({ ...r, worker: null })));
    const panel = await screen.findByRole("region", { name: "What ran it" });
    const cells = panel.querySelector(".vers") as HTMLElement;
    expect(cells).toHaveTextContent("worker: not recorded");
    expect(cells).toHaveTextContent("commit time: not recorded");
    expect(within(cells).getByText("Persona").parentElement).toHaveTextContent("not recorded");
    expect(cells).not.toHaveTextContent("worker: unknown");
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
    expect(rows.map((r) => r.textContent)).toEqual(["Implementationnot recordedunknownunknownunknown", "Review · specnot recordedunknownunknownunknown"]);
    expect(panel).toHaveTextContent("Nothing recorded what ran these steps");
  });

  it("says none recorded for a known step with no skill, apart from unknown", async () => {
    page([run("a", "implementation", ranUnder("v1", "aaaaaaa", []))]);
    const panel = await screen.findByRole("region", { name: "What ran it" });
    expect(within(panel).getAllByRole("row")[1]).toHaveTextContent("none recorded");
  });

  // What the client reads is checked as it is read, so a run whose provenance is not what the API promises
  // makes the whole ticket unreadable: the page says so, and no panel of it shows a half-built value.
  it.each([
    ["is missing", (body: Record<string, unknown>) => delete body["provenance"]],
    ["names a control plane that is not an object", (body: Record<string, unknown>) => void (body["provenance"] = { control_plane: "gone", executor: { known: false } })],
    ["has an executor whose skills are not a list", (body: Record<string, unknown>) => void (body["provenance"] = { control_plane: { known: false }, executor: { known: true, skills: "baseline", lenses: [] } })],
  ])("says the page could not be read, and shows no 'What ran it', when a run's provenance %s", async (_name, spoil) => {
    const body = wireTicket({ ...detail, workloads: [run("a", "implementation", ranUnder("v1", "aaaaaaa"))] });
    spoil(body.workloads[0] as unknown as Record<string, unknown>);
    const client = createClient(async (input) =>
      String(input).endsWith("/12") ? new Response(JSON.stringify(body), { status: 200 }) : new Response(JSON.stringify({ error: "no" }), { status: 404 }),
    );
    render(<TicketDetailPage client={client} repository="erinversfeldcodes/gazebolang" number={12} now={now} />);

    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
    expect(screen.queryByRole("region", { name: "What ran it" })).toBeNull();
    expect(screen.queryByText(/The same release and build ran every step/)).toBeNull();
  });
});
