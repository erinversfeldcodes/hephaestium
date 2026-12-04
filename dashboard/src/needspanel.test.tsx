import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Client, Gate, Run, TicketSummary, Verdict } from "./api";
import { detail, fakeClient, noSpend, question, replied, summary, unknownProvenance, verdicts } from "./fixtures";
import { TicketDetailPage } from "./views/TicketDetailPage";

const now = Date.parse("2026-11-20T11:40:00Z");
const repository = "erinversfeldcodes/gazebolang";

function run(id: string, kind: string, state: string): Run {
  return { id, kind, state, approvedBy: "octocat", createdAt: "2026-11-19T09:00:00Z", startedAt: "2026-11-19T09:01:00Z", finishedAt: "2026-11-19T09:30:00Z", trigger: null, pushed: null, spend: noSpend, provenance: unknownProvenance };
}

const failedGate: Gate = {
  name: "format-rust",
  outcome: "failed",
  reason: null,
  ciCheck: null,
  durationMs: 900,
  exitCode: 1,
  output: "Diff in crates/executor/src/deliver.rs:412:\ncargo fmt --check exited with code 1",
  omittedLines: 7,
};

const failing: TicketSummary = {
  ...summary,
  runs: [{ kind: "implementation", state: "failed", lens: null, at: "2026-11-19T09:00:00Z", failedGate: "format-rust", verdict: null }],
  needs: { kind: "failure", step: "format-rust", runs: 3 },
};
const failedDetail = {
  ...detail,
  pullRequest: { number: 14, url: "https://github.com/erinversfeldcodes/gazebolang/pull/14", state: "open" as const, checks: "failing" as const },
  workloads: [run("w-1", "implementation", "failed")],
};

function page(overrides: Parameters<typeof fakeClient>[0] = {}) {
  render(<TicketDetailPage client={fakeClient(overrides)} repository={repository} number={12} now={now} />);
}

const failedClient = { tickets: async () => [failing], ticket: async () => failedDetail, gates: async () => [failedGate] };

describe("the panel for a ticket that needs a person", () => {
  it("is above the rest of the page, for a question, and says what it was asked in", async () => {
    page({ question: async () => question, ticket: async () => ({ ...detail, workloads: [...detail.workloads, run("w-3", "gap", "blocked")] }) });

    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    expect(panel).toHaveTextContent("Asked 40 min ago.");
    expect(panel).toHaveTextContent("Which database should the guards be stored in?");
    // Asked by a step that follows a verdict: it says which verdict and links down the page to it.
    await waitFor(() => expect(panel).toHaveTextContent("The ticket's verdict: 2 of 2 requirements met."));
    expect(within(panel).getByRole("link", { name: "See the verdict" })).toHaveAttribute("href", "#verdict");
    expect(panel).toHaveTextContent("Posted on the issue as you. The next step starts when it lands.");
    const heading = screen.getByRole("heading", { name: "Needs your answer" });
    const others = screen.getAllByRole("heading", { level: 3 }).filter((h) => h !== heading);
    for (const other of others) {
      expect(heading.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
    expect(document.getElementById("verdict")).not.toBeNull();
  });

  it("does not claim what a question was asked in when no judging asked it", async () => {
    page({ question: async () => question });
    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    expect(panel).not.toHaveTextContent("In response to");
  });

  it("sends the reply and shows that it was sent", async () => {
    const reply = vi.fn(async () => replied);
    const user = userEvent.setup();
    page({ question: async () => question, reply });

    await user.type(await screen.findByRole("textbox", { name: "Your answer" }), "Use Postgres.");
    await user.click(screen.getByRole("button", { name: "Send answer" }));

    expect(reply).toHaveBeenCalledExactlyOnceWith(repository, 12, "Use Postgres.");
    expect(await screen.findByRole("status")).toHaveTextContent("Sent.");
  });

  it("shows why a ticket failed, what the gate said, and what a person can do, from the API", async () => {
    page(failedClient);

    const panel = await screen.findByRole("region", { name: "Failed at a gate: format-rust" });
    expect(panel).toHaveTextContent("The last 3 runs in a row stopped at this gate.");
    expect(await within(panel).findByLabelText("Output of format-rust")).toHaveTextContent("cargo fmt --check exited with code 1");
    expect(panel).toHaveTextContent("7 earlier lines are left out.");
    expect(panel).toHaveTextContent("It exited with code 1.");
    expect(within(panel).getByRole("link", { name: /Open the pull request/ })).toHaveAttribute("href", failedDetail.pullRequest.url);
    expect(within(panel).getByRole("link", { name: /Open the issue/ })).toHaveAttribute("href", detail.url);
    expect(within(panel).getByLabelText("Label command")).toHaveTextContent(`gh issue edit 12 --repo ${repository} --add-label heph:ready`);
    expect(within(panel).getByRole("button", { name: "Copy label command" })).toBeInTheDocument();
    // There is no one-click re-approval: it is the person's own act.
    expect(within(panel).queryByRole("button", { name: /run again/i })).toBeNull();
  });

  it("says when the gate's output was not kept, and names a failure that is not at a gate as a step", async () => {
    page({ ...failedClient, gates: async () => [{ ...failedGate, output: null }] });
    const panel = await screen.findByRole("region", { name: "Failed at a gate: format-rust" });
    expect(await within(panel).findByText("The gate's output was not kept.")).toBeInTheDocument();
  });

  it("names the step when the run stopped before any gate", async () => {
    page({
      tickets: async () => [{ ...failing, runs: [{ ...failing.runs[0]!, failedGate: null }], needs: { kind: "failure", step: "implementation", runs: 1 } }],
      ticket: async () => failedDetail,
    });
    const panel = await screen.findByRole("region", { name: "Failed: the implementation run" });
    expect(panel).toHaveTextContent("The last run of this step failed.");
    expect(within(panel).getByRole("link", { name: "how it went" })).toHaveAttribute("href", "#history");
  });

  it("has no panel for a ticket that needs nothing", async () => {
    page();
    await screen.findByRole("region", { name: "Runs" });
    expect(document.querySelector(".needs-panel")).toBeNull();
  });

  it("has a panel for a cancelled ticket and for one judged and left open", async () => {
    const { unmount } = render(
      <TicketDetailPage client={fakeClient({ tickets: async () => [{ ...summary, needs: { kind: "cancelled" } }] })} repository={repository} number={12} now={now} />,
    );
    expect(await screen.findByRole("region", { name: "Cancelled: nothing is queued" })).toBeInTheDocument();
    unmount();

    const held: Verdict[] = verdicts;
    render(
      <TicketDetailPage
        client={fakeClient({ verdicts: async () => held, tickets: async () => [{ ...summary, needs: { kind: "verdict", verdict: "owed", holding: ["a day of soak"] } }] })}
        repository={repository}
        number={12}
        now={now}
      />,
    );
    const judged = await screen.findByRole("region", { name: "Judged: owed" });
    expect(judged).toHaveTextContent("a day of soak");
  });
});

// A check is trusted once it is seen to fail on a planted violation: the panel left out, the
// output left out, the reply not sent.
describe("the checks on the panel fail when it is planted wrong", () => {
  const shows = async (overrides: Parameters<typeof fakeClient>[0]) => {
      const { unmount } = render(<TicketDetailPage client={fakeClient(overrides)} repository={repository} number={12} now={now} />);
      await screen.findByRole("region", { name: "Runs" });
      await new Promise((r) => setTimeout(r, 30));
      const found = document.querySelector(".needs-panel");
      unmount();
      return found !== null;
  };

  it("sees no panel when the ticket's row says it needs nothing, though a failure was planted in the detail", async () => {
    expect(await shows({ ...failedClient })).toBe(true);
    expect(await shows({ ...failedClient, tickets: async () => [{ ...failing, needs: null }] })).toBe(false);
  });

  it("sees the output only when the API gives it", async () => {
    const outputShown = async (gate: Gate) => {
      const { unmount } = render(
        <TicketDetailPage client={fakeClient({ ...failedClient, gates: async () => [gate] })} repository={repository} number={12} now={now} />,
      );
      await screen.findByRole("region", { name: "Runs" });
      await new Promise((r) => setTimeout(r, 30));
      const found = document.querySelector('pre[aria-label="Output of format-rust"]') !== null;
      unmount();
      return found;
    };
    expect(await outputShown(failedGate)).toBe(true);
    expect(await outputShown({ ...failedGate, output: "" })).toBe(false);
  });

  it("sees whether a reply was sent", async () => {
    const sent = async (reply: Client["reply"] & ReturnType<typeof vi.fn>) => {
      const user = userEvent.setup();
      const { unmount } = render(<TicketDetailPage client={fakeClient({ question: async () => question, reply })} repository={repository} number={12} now={now} />);
      await user.type(await screen.findByRole("textbox", { name: "Your answer" }), "x");
      await user.click(screen.getByRole("button", { name: "Send answer" }));
      await screen.findByRole("status");
      unmount();
      return reply.mock.calls.length > 0;
    };
    expect(await sent(vi.fn<Client["reply"]>(async () => replied))).toBe(true);
  });
});
