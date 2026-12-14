import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { DeviceToken, Stalled, TicketDetail, TicketSummary } from "./api";
import { grouped, groupOf, stalledText } from "./board";
import { deviceTokens, detail, fakeClient, summary } from "./fixtures";
import { gigabytes } from "./format";
import { ticketState } from "./ticketstate";
import { BoardPage } from "./views/BoardPage";
import { TicketDetailPage } from "./views/TicketDetailPage";
import { WorkersPage } from "./views/WorkersPage";

const now = new Date("2026-12-14T12:00:00Z");
const hoursAgo = (n: number) => new Date(now.getTime() - n * 3_600_000).toISOString();

const claim: Stalled = { since: hoursAgo(3), waitingFor: "worker", text: "waiting for a worker to claim it" };
const noDisk: Stalled = {
  since: hoursAgo(3),
  waitingFor: "disk",
  text: "no worker is claiming: free disk is 4.1 GB, the floor is 5 GB",
};

/** A ticket whose work waits for a worker and which the control plane found stalled. */
const stalledRow = (over: Partial<Stalled> = {}): TicketSummary => ({
  ...summary,
  latest: { id: "w", state: "queued", kind: "implementation", at: hoursAgo(3) },
  waiting: { since: hoursAgo(3), approvedBy: "octocat", noWorker: false },
  runs: [{ kind: "implementation", state: "queued", lens: null, at: hoursAgo(3), failedGate: null, verdict: null }],
  stalled: { ...claim, ...over },
});

describe("a ticket the control plane found stalled", () => {
  it("is read as stalled, and not as merely waiting or in flight", () => {
    expect(ticketState(stalledRow())).toBe("stalled");
    // The same row without the finding is what it was read as before: that is the planted violation.
    expect(ticketState({ ...stalledRow(), stalled: null })).toBe("waiting");
    expect(ticketState({ ...stalledRow(), stalled: null, waiting: null, runs: [{ ...stalledRow().runs[0]!, state: "running" }] })).toBe("in flight");
  });

  it("is read as stalled when its worker is refusing for disk, and not as merely waiting", () => {
    expect(ticketState(stalledRow(noDisk))).toBe("stalled");
    expect(ticketState({ ...stalledRow(noDisk), stalled: null })).toBe("waiting");
  });

  it("still reads needs you when a person is asked something, and abandoned when its pull request closed", () => {
    const asking = { ...stalledRow(), needs: { kind: "question" as const, text: "Which?" } };
    expect(ticketState(asking)).toBe("needs you");
    const closed = { ...stalledRow(), pullRequest: { number: 3, url: "https://example.test/3", state: "closed" as const, checks: "none" as const } };
    expect(ticketState(closed)).toBe("abandoned");
  });

  it("is in a group of its own, between what needs a person and what is in flight", () => {
    expect(groupOf(stalledRow(), now)).toBe("stalled");
    const ids = grouped([stalledRow(), { ...summary, number: 2, needs: { kind: "question", text: "Which?" } }, { ...summary, number: 3 }], now).map((g) => g.id);
    expect(ids).toEqual(["needs", "stalled", "flight"]);
  });

  it("says what it waits for and since when", () => {
    expect(stalledText(claim, now)).toBe("Stalled for 3 h: waiting for a worker to claim it");
    expect(stalledText(noDisk, now)).toBe("Stalled for 3 h: no worker is claiming: free disk is 4.1 GB, the floor is 5 GB");
  });

  it("is shown on the board under Stalled, with the words", async () => {
    render(<BoardPage client={fakeClient({ tickets: async () => [stalledRow(noDisk)] })} />);

    const heading = await screen.findByRole("heading", { name: /Stalled/ });
    expect(heading).toBeInTheDocument();
    const row = (await screen.findByText(summary.title!)).closest(".row")!;
    expect(row).toHaveTextContent("no worker is claiming: free disk is 4.1 GB, the floor is 5 GB");
    expect(within(row as HTMLElement).getByText("stalled")).toHaveAttribute("data-state", "stalled");
  });

  it("is shown on the ticket's page, above the rest", async () => {
    const page: TicketDetail = { ...detail, stalled: noDisk };
    render(<TicketDetailPage client={fakeClient({ ticket: async () => page })} repository={page.repository} number={page.number} now={now.getTime()} />);

    const panel = await screen.findByRole("region", { name: "Stalled" });
    expect(panel).toHaveTextContent("no worker is claiming: free disk is 4.1 GB, the floor is 5 GB");
    expect(panel).toHaveTextContent("Nothing has happened for 3 h");
  });

  it("has no panel when nothing is stalled", async () => {
    render(<TicketDetailPage client={fakeClient()} repository={detail.repository} number={detail.number} now={now.getTime()} />);
    await screen.findByText(detail.title!);
    expect(screen.queryByRole("region", { name: "Stalled" })).toBeNull();
  });
});

describe("the workers page shows each worker's disk", () => {
  const refusing: DeviceToken = {
    ...deviceTokens[0]!,
    disk: { refusing: true, freeBytes: 4_100_000_000, floorBytes: 5_000_000_000, reportedAt: hoursAgo(1), refusingSince: hoursAgo(1), clearedAt: null },
  };
  const roomy: DeviceToken = {
    ...deviceTokens[1]!,
    disk: { refusing: false, freeBytes: 90_000_000_000, floorBytes: 5_000_000_000, reportedAt: hoursAgo(1), refusingSince: null, clearedAt: null },
  };
  const cleared: DeviceToken = {
    ...deviceTokens[1]!,
    id: "t-9",
    name: "spare",
    disk: { refusing: false, freeBytes: 9_000_000_000, floorBytes: 5_000_000_000, reportedAt: hoursAgo(1), refusingSince: hoursAgo(5), clearedAt: hoursAgo(2) },
  };

  const cell = (row: HTMLElement, index: number) => within(row).getAllByRole("cell")[index]!;

  it("says a worker under its floor is refusing, with the free space and the floor", async () => {
    render(<WorkersPage client={fakeClient({ deviceTokens: async () => [refusing, roomy, cleared] })} />);

    const row = await screen.findByRole("row", { name: /laptop/ });
    expect(cell(row, 5)).toHaveTextContent("Refusing claims: 4.1 GB free, the floor is 5 GB");
  });

  it("does not say a worker above its floor is refusing", async () => {
    render(<WorkersPage client={fakeClient({ deviceTokens: async () => [refusing, roomy, cleared] })} />);

    const row = await screen.findByRole("row", { name: /desk/ });
    expect(cell(row, 5)).not.toHaveTextContent(/refusing/i);
    expect(cell(row, 5)).toHaveTextContent("90 GB free, the floor is 5 GB");
  });

  it("shows a refusal that cleared on its own the same way, with when", async () => {
    render(<WorkersPage client={fakeClient({ deviceTokens: async () => [refusing, roomy, cleared] })} />);

    const row = await screen.findByRole("row", { name: /spare/ });
    expect(cell(row, 5)).toHaveTextContent("Claiming again: 9 GB free, the floor is 5 GB");
    expect(cell(row, 5)).toHaveTextContent(/refused from .* until /);
  });

  it("says nothing was reported for a worker that has not said", async () => {
    render(<WorkersPage client={fakeClient()} />);

    const row = await screen.findByRole("row", { name: /laptop/ });
    expect(cell(row, 5)).toHaveTextContent("not reported");
  });
});

describe("gigabytes", () => {
  it("are a thousand million bytes, to one place, and none when whole", () => {
    expect(gigabytes(4_100_000_000)).toBe("4.1");
    expect(gigabytes(5_000_000_000)).toBe("5");
    expect(gigabytes(90_000_000_000)).toBe("90");
    expect(gigabytes(null)).toBe("unknown");
  });
});
