import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createClient, type QueueEntry } from "./api";
import { fakeClient } from "./fixtures";
import { QueuePage } from "./views/QueuePage";

const NOW = Date.parse("2026-12-01T12:00:00Z");
const from = (ms: number) => new Date(NOW + ms).toISOString();

const entry = (id: string, ticket: number, over: Partial<QueueEntry> = {}): QueueEntry => ({
  id,
  repository: "o/r",
  ticket,
  title: `Ticket ${ticket}`,
  kind: "implementation",
  lens: null,
  createdAt: from(-600_000),
  dueAt: from(600_000),
  pinned: false,
  waitsFor: "a free worker",
  ...over,
});

const rows = [entry("a", 1), entry("b", 2, { kind: "review", lens: "spec", pinned: true }), entry("c", 3, { waitsFor: "held at the limit: open 3/3" })];

const row = (name: string) => screen.getByRole("link", { name }).closest("li") as HTMLElement;
const button = (name: string, label: string) => within(row(name)).getByRole("button", { name: label });

describe("the queue page", () => {
  // Only the clock is held: the page's reads and the keyboard still run on real timers.
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(NOW);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("lists what waits in the order given, with its kind, what it waits for and whether it is pinned", async () => {
    render(<QueuePage client={fakeClient({ queue: async () => rows })} />);

    await screen.findByRole("link", { name: "Ticket 1" });
    expect(screen.getAllByRole("link").map((l) => l.textContent)).toEqual(["Ticket 1", "Ticket 2", "Ticket 3"]);
    expect(row("Ticket 2")).toHaveTextContent("o/r #2 \u00b7 review spec \u00b7 queued 10 min ago");
    expect(row("Ticket 2")).toHaveTextContent("pinned");
    expect(row("Ticket 3")).toHaveTextContent("held at the limit: open 3/3");
  });

  it("says when each run is due, and that one already past its time is due now", async () => {
    const soon = entry("a", 1, { dueAt: from(25 * 60_000) });
    const hours = entry("b", 2, { dueAt: from(3 * 3_600_000) });
    const under = entry("e", 5, { dueAt: from(30_000) });
    const late = entry("c", 3, { dueAt: from(-60_000) });
    const unknown = entry("d", 4, { dueAt: null });
    render(<QueuePage client={fakeClient({ queue: async () => [soon, hours, under, late, unknown] })} />);

    await screen.findByRole("link", { name: "Ticket 1" });
    expect(row("Ticket 1")).toHaveTextContent("due in 25 min");
    expect(row("Ticket 2")).toHaveTextContent("due in 3 h");
    expect(row("Ticket 5")).toHaveTextContent("due in under a minute");
    expect(row("Ticket 3")).toHaveTextContent("due now");
    expect(row("Ticket 4")).not.toHaveTextContent("due");
  });

  it("disables what cannot apply and says why", async () => {
    render(<QueuePage client={fakeClient({ queue: async () => rows })} />);
    await screen.findByRole("link", { name: "Ticket 1" });

    for (const label of ["Move to top", "Move up"]) {
      expect(button("Ticket 1", label)).toBeDisabled();
      expect(button("Ticket 1", label)).toHaveAccessibleDescription("It is already first.");
    }
    for (const label of ["Move down", "Move to bottom"]) {
      expect(button("Ticket 3", label)).toBeDisabled();
      expect(button("Ticket 3", label)).toHaveAccessibleDescription("It is already last.");
    }
    expect(button("Ticket 2", "Move up")).toBeEnabled();
  });

  it("sends each move, says what was answered and reads the list again", async () => {
    let current = rows;
    const move = vi.fn(async () => {
      current = [rows[1]!, rows[0]!, rows[2]!];
      return { ok: true as const, value: null };
    });
    render(<QueuePage client={fakeClient({ queue: async () => current, move })} />);
    await screen.findByRole("link", { name: "Ticket 1" });

    await userEvent.click(button("Ticket 2", "Move to top"));

    expect(move).toHaveBeenCalledExactlyOnceWith("b", { kind: "top" });
    expect(await screen.findByRole("status")).toHaveTextContent("Moved Ticket 2.");
    expect(screen.getAllByRole("link").map((l) => l.textContent)).toEqual(["Ticket 2", "Ticket 1", "Ticket 3"]);
  });

  it.each([
    ["Move up", { kind: "up", by: 1 }],
    ["Move down", { kind: "down", by: 1 }],
    ["Move to bottom", { kind: "bottom" }],
  ] as const)("%s sends exactly that move for the run it is on", async (label, sent) => {
    const move = vi.fn(async () => ({ ok: true as const, value: null }));
    render(<QueuePage client={fakeClient({ queue: async () => rows, move })} />);
    await screen.findByRole("link", { name: "Ticket 1" });

    await userEvent.click(button("Ticket 2", label));

    expect(move).toHaveBeenCalledExactlyOnceWith("b", sent);
  });

  it("marks only the run that is pinned", async () => {
    render(<QueuePage client={fakeClient({ queue: async () => rows })} />);
    await screen.findByRole("link", { name: "Ticket 1" });

    expect(row("Ticket 2")).toHaveTextContent("pinned");
    expect(row("Ticket 1")).not.toHaveTextContent("pinned");
    expect(row("Ticket 3")).not.toHaveTextContent("pinned");
  });

  it("says a run that is alone is the only one, and not that it is first", async () => {
    render(<QueuePage client={fakeClient({ queue: async () => [rows[0]!] })} />);
    await screen.findByRole("link", { name: "Ticket 1" });

    expect(button("Ticket 1", "Move up")).toHaveAccessibleDescription("It is the only one waiting.");
  });

  it("keeps the list in place while it is read again, so the keyboard keeps its place", async () => {
    let reads = 0;
    const queue = async () => {
      reads += 1;
      return reads === 1 ? rows : new Promise<typeof rows>(() => undefined);
    };
    const move = async () => ({ ok: true as const, value: null });
    render(<QueuePage client={fakeClient({ queue, move })} />);
    await screen.findByRole("link", { name: "Ticket 1" });
    const before = button("Ticket 2", "Move down");

    await userEvent.click(before);
    await screen.findByText("Moved Ticket 2.");

    expect(reads).toBe(2);
    expect(screen.queryByText("Loading")).not.toBeInTheDocument();
    expect(button("Ticket 2", "Move down")).toBe(before);
  });

  it("says why a move was refused", async () => {
    const move = async () => ({ ok: false as const, error: "the workload is not waiting" });
    render(<QueuePage client={fakeClient({ queue: async () => rows, move })} />);
    await screen.findByRole("link", { name: "Ticket 1" });

    await userEvent.click(button("Ticket 2", "Move down"));

    expect(await screen.findByRole("status")).toHaveTextContent("Ticket 2 was not moved: the workload is not waiting");
  });

  it("says when nothing waits", async () => {
    render(<QueuePage client={fakeClient({ queue: async () => [] })} />);
    expect(await screen.findByText("Nothing is waiting.")).toBeInTheDocument();
  });

  it("reads the queue and posts a move with the session's token", async () => {
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(input), init]);
      const body = String(input) === "/api/csrf" ? { csrfToken: "t" } : String(input) === "/api/queue"
        ? { waiting: [{ id: "a", repository: "o/r", ticket: 1, title: null, kind: "gap", lens: null, created_at: "2026-12-01T00:00:00Z", due_at: "2026-12-01T00:30:00Z", pinned: true, waits_for: "a free worker" }] }
        : { moved: true };
      return new Response(JSON.stringify(body), { status: 200 });
    });
    const client = createClient(fetcher);

    expect(await client.queue()).toEqual([
      { id: "a", repository: "o/r", ticket: 1, title: null, kind: "gap", lens: null, createdAt: "2026-12-01T00:00:00Z", dueAt: "2026-12-01T00:30:00Z", pinned: true, waitsFor: "a free worker" },
    ]);
    expect(await client.move("a", { kind: "up", by: 1 })).toEqual({ ok: true, value: null });

    const [path, init] = calls.at(-1)!;
    expect(path).toBe("/api/workloads/a/move");
    expect(init?.method).toBe("POST");
    expect(init?.body).toBe(JSON.stringify({ up: 1 }));
    expect((init?.headers as Record<string, string>)["x-csrf-token"]).toBe("t");
  });

  it.each([
    [{ kind: "top" }, { to: "top" }],
    [{ kind: "bottom" }, { to: "bottom" }],
    [{ kind: "up", by: 2 }, { up: 2 }],
    [{ kind: "down", by: 3 }, { down: 3 }],
  ] as const)("writes the move %j to the control plane as %j", async (move, wire) => {
    const bodies: unknown[] = [];
    const fetcher = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) !== "/api/csrf") bodies.push(init?.body);
      return new Response(JSON.stringify(String(input) === "/api/csrf" ? { csrfToken: "t" } : { moved: true }), { status: 200 });
    });

    await createClient(fetcher).move("a", move);

    expect(bodies).toEqual([JSON.stringify(wire)]);
  });
});
