import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiError, type Client, type SpendDay } from "./api";
import { CancelRun } from "./CancelRun";
import { AgentSaid } from "./AgentSaid";
import { alerts, detail, fakeClient, question, slo } from "./fixtures";
import { parseRoute } from "./route";
import { heightOf } from "./spendpage";
import { minutesAfter, run } from "./test-helpers";
import { BoardPage } from "./views/BoardPage";
import { HealthPage } from "./views/HealthPage";
import { LabellingPage } from "./views/LabellingPage";
import { SpendPage } from "./views/SpendPage";
import { TicketDetailPage } from "./views/TicketDetailPage";

// States a page can be in that the tests of each page left out: a read or a write that fails, a
// read that arrives out of order, and a figure that is nothing.

const down = () => Promise.reject(new ApiError(500, "down"));

describe("the health page when one of its two reads fails", () => {
  it("still shows the indicators when the alerts cannot be read, and says the alerts could not be", async () => {
    render(<HealthPage client={fakeClient({ alerts: down })} days={null} />);
    expect(await screen.findByRole("article", { name: "Runs delivering" })).toBeInTheDocument();
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
    expect(screen.queryByRole("list", { name: "Alerts true now" })).toBeNull();
  });

  it("still shows the alerts when the indicators cannot be read, and says the indicators could not be", async () => {
    render(<HealthPage client={fakeClient({ slo: down })} days={null} />);
    expect(await screen.findByRole("list", { name: "Alerts true now" })).toHaveTextContent(alerts[0]!.name);
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
    expect(screen.queryByRole("article")).toBeNull();
    expect(slo.indicators.length).toBeGreaterThan(0);
  });
});

describe("answering a question when the control plane cannot be reached", () => {
  it("says so, keeps what was written, and lets the person send it again", async () => {
    const user = userEvent.setup();
    const reply = vi.fn<Client["reply"]>().mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce({ commented: true, approved: true, error: null });
    render(<TicketDetailPage client={fakeClient({ question: async () => question, reply })} repository="erinversfeldcodes/gazebolang" number={12} now={minutesAfter(0)} />);

    const box = await screen.findByRole("textbox", { name: "Your answer" });
    await user.type(box, "Use Postgres.");
    await user.click(screen.getByRole("button", { name: "Send answer" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("could not be reached, and nothing was changed");
    expect(screen.getByRole("textbox", { name: "Your answer" })).toHaveValue("Use Postgres.");
    await user.click(screen.getByRole("button", { name: "Send answer" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Sent.");
    expect(reply).toHaveBeenCalledTimes(2);
  });
});

describe("a run that has not started and has not ended", () => {
  it("is shown on the ticket page as running, with no start and no end, without a time that is not a time", async () => {
    const going = run("a", "implementation", "running", 0, null, { startedAt: null });
    render(<TicketDetailPage client={fakeClient({ ticket: async () => ({ ...detail, workloads: [going] }) })} repository="erinversfeldcodes/gazebolang" number={12} now={minutesAfter(30)} />);
    const how = await screen.findByRole("region", { name: "How it went" });
    expect(how).toHaveTextContent("The run is still going.");
    expect(how).not.toHaveTextContent("NaN");
    expect(how).not.toHaveTextContent("Invalid");
  });

  it("says a ticket with no run at all has nothing to say of how it went, and shows no time", async () => {
    render(<TicketDetailPage client={fakeClient({ ticket: async () => ({ ...detail, workloads: [] }) })} repository="erinversfeldcodes/gazebolang" number={12} now={minutesAfter(30)} />);
    await screen.findByRole("heading", { name: "Teach the parser about guards" });
    expect(document.body).not.toHaveTextContent("NaN");
  });
});

describe("the labelling page when the queue cannot be read", () => {
  it("says it could not be read, and offers no decision", async () => {
    render(<LabellingPage client={fakeClient({ labelQueue: down })} repository={null} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
    expect(screen.queryByRole("button", { name: /Right, it is a problem/ })).toBeNull();
  });
});

describe("cancelling a run when the session has ended", () => {
  it("says it was not cancelled and why, as an alert, and leaves the run as it was", async () => {
    const user = userEvent.setup();
    const cancel = vi.fn<Client["cancel"]>(async () => ({ ok: false, error: "Your session cannot make this change: sign in again." }));
    const changed = vi.fn();
    render(<CancelRun client={fakeClient({ cancel })} runId="w-2" state="running" label="review run" onChanged={changed} />);

    await user.click(screen.getByRole("button", { name: "Cancel review run" }));
    await user.click(screen.getByRole("button", { name: "Yes, cancel it" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Not cancelled: Your session cannot make this change: sign in again.");
    expect(screen.queryByText("Cancelled.")).toBeNull();
  });
});

describe("the figures of a page that spent nothing", () => {
  it("draws no column higher than none, and never a height that is not a number, when every day is zero", () => {
    expect(heightOf(0, 0)).toBe(0);
    expect(heightOf(0, 5)).toBe(0);
    expect(Number.isNaN(heightOf(0, 0))).toBe(false);
  });
});

describe("a board row of a ticket that merged and has no time for it", () => {
  it("is on the board and says it merged, with the last run's time, not a time it does not hold", async () => {
    const merged = { ...detail, pullRequest: { number: 1, url: "https://github.com/o/r/pull/1", state: "merged" as const, checks: "passing" as const }, mergedAt: null, settledAt: null };
    const row = { repository: "o/r", number: 5, title: "Merged without a time", workloads: 1, settledAt: null, latest: { id: "w-1", state: "completed", kind: "implementation", at: "2026-11-20T10:00:00Z" }, waiting: null, pullRequest: merged.pullRequest, runs: [], spendUsd: 1, needs: null, held: null, stalled: null, approvedAt: null, mergedAt: null };
    render(<BoardPage client={fakeClient({ tickets: async () => [row] })} />);
    const shown = await screen.findByText("Merged without a time");
    expect(shown.closest(".row")).toHaveTextContent(/merged, last run/);
    expect(shown.closest(".row")).not.toHaveTextContent("NaN");
  });
});

describe("what the agent said when a read again fails", () => {
  it("shows that it could not be read, offers to read again, and shows the words once a read works", async () => {
    const user = userEvent.setup();
    const agentText = vi
      .fn<Client["agentText"]>()
      .mockResolvedValueOnce({ account: "first words", question: null, diagnosis: null, findings: [] })
      .mockRejectedValueOnce(new Error("down"))
      .mockResolvedValueOnce({ account: "later words", question: null, diagnosis: null, findings: [] });
    render(<AgentSaid client={fakeClient({ agentText })} runId="w-1" />);

    await user.click(screen.getByRole("button", { name: "Read what the agent said" }));
    expect(await screen.findByText("first words")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Read again" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
    await user.click(screen.getByRole("button", { name: "Read again" }));
    expect(await screen.findByText("later words")).toBeVisible();
  });
});

describe("a read that arrives after the person has moved on", () => {
  it("shows the repository asked for last, though the one asked for first answers after it", async () => {
    const day = (usd: number): SpendDay[] => [{ day: "2026-11-20", totals: { usd } }];
    let late: (days: SpendDay[]) => void = () => {};
    const spendDays = vi.fn<Client["spendDays"]>(async (repository) => (repository === "o/first" ? new Promise<SpendDay[]>((resolve) => (late = resolve)) : day(2)));
    const client = fakeClient({ spendDays });
    const view = render(<SpendPage client={client} repository="o/first" now={Date.parse("2026-11-20T12:00:00Z")} />);
    view.rerender(<SpendPage client={client} repository="o/second" now={Date.parse("2026-11-20T12:00:00Z")} />);

    expect(await screen.findByText(/o\/second, the last 14 days/)).toBeInTheDocument();
    await act(async () => late(day(99)));
    await waitFor(() => expect(spendDays).toHaveBeenCalledTimes(2));
    expect(screen.getByText(/o\/second, the last 14 days/)).toBeInTheDocument();
    expect(screen.queryByText(/o\/first/)).toBeNull();
    expect(within(document.body).queryByText("$99.00")).toBeNull();
  });
});

describe("the fleet page asked for a number of slots the control plane would refuse", () => {
  it.each(["0", "65", "-1", "abc", "2.5", "1e3", ""])("is read as none, so the page shows the connected ones: slots=%s", (asked) => {
    expect(parseRoute("/fleet", `?slots=${asked}`)).toEqual({ page: "fleet", slots: null });
  });

  it("keeps the first and the last it takes", () => {
    expect(parseRoute("/fleet", "?slots=1")).toEqual({ page: "fleet", slots: 1 });
    expect(parseRoute("/fleet", "?slots=64")).toEqual({ page: "fleet", slots: 64 });
  });
});
