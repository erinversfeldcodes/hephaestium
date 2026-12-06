import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Client, Written, Cancelled } from "./api";
import { createClient } from "./api";
import { CancelRun } from "./CancelRun";
import { detail, fakeClient, noSpend, runDetail, unknownProvenance } from "./fixtures";
import type { Follow } from "./stream";
import { RunPage } from "./views/RunPage";
import { TicketDetailPage } from "./views/TicketDetailPage";

const never: Follow = () => new Promise(() => undefined);
const cancelled: Written<Cancelled> = { ok: true, value: { state: "cancelled" } };

function control(state: string, cancel: Client["cancel"] = vi.fn(async () => cancelled), onChanged = () => undefined) {
  const client = fakeClient({ cancel });
  render(<CancelRun client={client} runId="w-7" state={state} label="the implementation" onChanged={onChanged} />);
  return cancel;
}

describe("the control to cancel a run", () => {
  it.each(["queued", "preparing", "running", "gating"])("is shown for a run that is %s", (state) => {
    control(state);
    expect(screen.getByRole("button", { name: "Cancel the implementation" })).toBeInTheDocument();
  });

  it.each(["completed", "failed", "cancelled", "timed_out", "blocked", "pushed", "opening"])("is not shown for a run that is %s", (state) => {
    control(state);
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("asks before it sends, in the page, and sends nothing until the person says yes", async () => {
    const user = userEvent.setup();
    const cancel = vi.fn<Client["cancel"]>(async () => cancelled);
    control("running", cancel);

    await user.click(screen.getByRole("button", { name: /^Cancel/ }));
    const confirm = screen.getByRole("group", { name: "Confirm cancelling the implementation" });
    expect(confirm).toHaveTextContent("Its worker is asked to stop it");
    expect(cancel).not.toHaveBeenCalled();
    // The safe choice has the focus.
    expect(within(confirm).getByRole("button", { name: "No, keep it" })).toHaveFocus();

    await user.click(within(confirm).getByRole("button", { name: "Yes, cancel it" }));
    expect(cancel).toHaveBeenCalledExactlyOnceWith("w-7");
  });

  it("says before it is sent that a queued run ends at once", async () => {
    const user = userEvent.setup();
    control("queued");
    await user.click(screen.getByRole("button", { name: /^Cancel/ }));
    expect(screen.getByRole("group")).toHaveTextContent("It has not started, so it ends at once.");
  });

  it("says before it is sent that a run that is going on is asked to stop, and does not say it ends at once", async () => {
    const user = userEvent.setup();
    control("running");
    await user.click(screen.getByRole("button", { name: /^Cancel/ }));
    expect(screen.getByRole("group")).toHaveTextContent("asked to stop");
    expect(screen.getByRole("group")).not.toHaveTextContent("ends at once");
  });

  it("sends nothing when the person keeps the run, and gives the focus back to the control", async () => {
    const user = userEvent.setup();
    const cancel = control("running");
    await user.click(screen.getByRole("button", { name: /^Cancel/ }));
    await user.keyboard("{Enter}");

    expect(cancel).not.toHaveBeenCalled();
    expect(screen.queryByRole("group")).toBeNull();
    expect(screen.getByRole("button", { name: "Cancel the implementation" })).toHaveFocus();
  });

  it("shows what the control plane answered: cancelled, asked to stop, or why it was not", async () => {
    const user = userEvent.setup();
    const answers: Written<Cancelled>[] = [cancelled, { ok: true, value: { state: "cancelling" } }, { ok: false, error: "the workload has ended already" }];
    const said: string[] = [];
    for (const answer of answers) {
      const { unmount } = render(<CancelRun client={fakeClient({ cancel: async () => answer })} runId="w-7" state="running" label="the implementation" onChanged={() => undefined} />);
      await user.click(screen.getByRole("button", { name: /^Cancel/ }));
      await user.click(screen.getByRole("button", { name: "Yes, cancel it" }));
      const text = (await screen.findByText(/Cancelled\.|Asked to stop|Not cancelled/)).textContent!;
      said.push(text);
      if (!answer.ok) expect(screen.getByRole("alert")).toBeInTheDocument();
      else expect(screen.getByRole("status")).toBeInTheDocument();
      unmount();
    }
    expect(said).toEqual(["Cancelled.", "Asked to stop. The run ends as cancelled when its worker says so.", "Not cancelled: the workload has ended already"]);
  });

  it("says so when the control plane cannot be reached, and tells the page to read the run again once it answers", async () => {
    const user = userEvent.setup();
    const changed = vi.fn();
    control("running", async () => Promise.reject(new TypeError("offline")), changed);
    await user.click(screen.getByRole("button", { name: /^Cancel/ }));
    await user.click(screen.getByRole("button", { name: "Yes, cancel it" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be reached, and nothing was changed");
    expect(changed).toHaveBeenCalledOnce();
  });
});

describe("where the control is", () => {
  it("is on a running run's page, which is read again once it is answered", async () => {
    const user = userEvent.setup();
    let reads = 0;
    render(
      <RunPage
        client={fakeClient({ workload: async () => ({ ...runDetail, state: reads++ === 0 ? "running" : "cancelled" }), cancel: async () => ({ ok: true, value: { state: "cancelling" } }) })}
        id="w-2"
        follow={never}
      />,
    );
    await user.click(await screen.findByRole("button", { name: "Cancel review run" }));
    await user.click(screen.getByRole("button", { name: "Yes, cancel it" }));

    expect(await screen.findByText(/Asked to stop/)).toBeInTheDocument();
    expect(await screen.findByText("cancelled")).toHaveAttribute("data-state", "cancelled");
  });

  it("is not on a finished run's page", async () => {
    render(<RunPage client={fakeClient({ workload: async () => ({ ...runDetail, state: "completed" }) })} id="w-2" follow={never} />);
    await screen.findByText("finished");
    expect(screen.queryByRole("button", { name: /^Cancel/ })).toBeNull();
  });

  it("is in the ticket page's runs for a queued or running run, and not for a finished one", async () => {
    const run = (id: string, kind: string, state: string) => ({ ...detail.workloads[0]!, id, kind, state, spend: noSpend, provenance: unknownProvenance });
    render(
      <TicketDetailPage
        client={fakeClient({ ticket: async () => ({ ...detail, workloads: [run("a", "implementation", "completed"), run("b", "review", "queued"), run("c", "review", "running")] }) })}
        repository="erinversfeldcodes/gazebolang"
        number={12}
      />,
    );
    const table = await screen.findByRole("table", { name: "Runs in a table" });
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows.map((r) => within(r).queryAllByRole("button").length)).toEqual([0, 1, 1]);
    expect(within(rows[1]!).getByRole("button", { name: "Cancel Review" })).toBeInTheDocument();
  });

  it("sends a cancel from the ticket page, and reads the ticket again", async () => {
    const user = userEvent.setup();
    let reads = 0;
    const cancel = vi.fn<Client["cancel"]>(async () => cancelled);
    render(
      <TicketDetailPage
        client={fakeClient({
          cancel,
          ticket: async () => {
            reads += 1;
            return detail;
          },
        })}
        repository="erinversfeldcodes/gazebolang"
        number={12}
      />,
    );
    const table = await screen.findByRole("table", { name: "Runs in a table" });
    await user.click(within(table).getByRole("button", { name: /^Cancel/ }));
    expect(cancel).not.toHaveBeenCalled();
    await user.click(within(table).getByRole("button", { name: "Yes, cancel it" }));

    expect(cancel).toHaveBeenCalledExactlyOnceWith("w-2");
    expect(await within(table).findByText("Cancelled.")).toBeInTheDocument();
    expect(reads).toBeGreaterThan(1);
  });
});

describe("the client's cancel", () => {
  const csrf = { csrfToken: "token-1" };
  const exchange = (cancelStatus: number, cancelBody: unknown) =>
    vi.fn<typeof fetch>(async (input) =>
      String(input) === "/api/csrf" ? new Response(JSON.stringify(csrf), { status: 200 }) : new Response(JSON.stringify(cancelBody), { status: cancelStatus }),
    );

  it("posts to the run's own address with the session's token, and reads what the control plane says", async () => {
    const fetcher = exchange(202, { state: "cancelling" });
    const result = await createClient(fetcher).cancel("w 1");

    expect(result).toEqual({ ok: true, value: { state: "cancelling" } });
    const post = fetcher.mock.calls.find(([, init]) => init?.method === "POST")!;
    expect(post[0]).toBe("/api/workloads/w%201/cancel");
    expect((post[1]?.headers as Record<string, string>)["x-csrf-token"]).toBe("token-1");
    expect(await createClient(exchange(200, { state: "cancelled" })).cancel("w")).toEqual({ ok: true, value: { state: "cancelled" } });
  });

  it("is a refusal, not an error, when the run has ended, has nothing to stop, or is not there", async () => {
    expect(await createClient(exchange(409, { error: "the workload has ended already" })).cancel("w")).toEqual({ ok: false, error: "the workload has ended already" });
    expect(await createClient(exchange(404, { error: "not found" })).cancel("w")).toEqual({ ok: false, error: "not found" });
  });

  it("sends nothing without the session's token", async () => {
    const fetcher = vi.fn<typeof fetch>(async () => new Response("{}", { status: 401 }));
    const result = await createClient(fetcher).cancel("w");
    expect(result.ok).toBe(false);
    expect(fetcher.mock.calls.every(([, init]) => init?.method === "GET")).toBe(true);
  });

  it("does not take an answer of a state it does not know as having worked", async () => {
    const result = await createClient(exchange(200, { state: "vanished" })).cancel("w");
    expect(result.ok).toBe(false);
  });
});

describe("a run's page when the run it shows changes", () => {
  it("shows nothing of the run before until the next one is read, and does not say the next one was cancelled", async () => {
    const user = userEvent.setup();
    let release: () => void = () => undefined;
    const second = new Promise<void>((resolve) => (release = resolve));
    const client = fakeClient({
      workload: async (id) => {
        if (id === "w-b") await second;
        return { ...runDetail, id, kind: id === "w-a" ? "implementation" : "review", state: "running" };
      },
    });
    const view = render(<RunPage client={client} id="w-a" follow={never} />);

    await user.click(await screen.findByRole("button", { name: /^Cancel/ }));
    await user.click(screen.getByRole("button", { name: "Yes, cancel it" }));
    expect(await screen.findByText("Cancelled.")).toBeVisible();

    view.rerender(<RunPage client={client} id="w-b" follow={never} />);
    expect(screen.queryByText("Cancelled.")).toBeNull();
    expect(screen.queryByRole("heading", { name: /implementation/ })).toBeNull();

    release();
    expect(await screen.findByRole("heading", { name: /review/ })).toBeVisible();
    expect(screen.queryByText("Cancelled.")).toBeNull();
    expect(screen.getByRole("button", { name: /^Cancel/ })).toBeVisible();
  });
});
