import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Client, Gate, Needs, Question, Run, TicketDetail, Verdict } from "./api";
import { detail, fakeClient, noSpend, question, replied, unknownProvenance, verdicts } from "./fixtures";
import { TicketDetailPage } from "./views/TicketDetailPage";

const now = Date.parse("2026-11-20T11:40:00Z");
const repository = "erinversfeldcodes/gazebolang";

function run(id: string, kind: string, state: string, over: Partial<Run> = {}): Run {
  return { id, kind, state, approvedBy: "octocat", createdAt: "2026-11-19T09:00:00Z", startedAt: "2026-11-19T09:01:00Z", finishedAt: "2026-11-19T09:30:00Z", trigger: null, pushed: null, branch: null, failedGate: null, worker: null, did: null, spend: noSpend, provenance: unknownProvenance, ...over };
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

const branch = { name: "heph/12-format", url: "https://github.com/erinversfeldcodes/gazebolang/tree/heph/12-format" };
const failure: Needs = { kind: "failure", step: "format-rust", runs: 3, reason: "the format-rust gate failed" };
const failedDetail: TicketDetail = {
  ...detail,
  pullRequest: { number: 14, url: "https://github.com/erinversfeldcodes/gazebolang/pull/14", state: "open" as const, checks: "failing" as const },
  needs: failure,
  workloads: [run("w-1", "implementation", "failed", { failedGate: "format-rust", branch })],
};

function page(overrides: Parameters<typeof fakeClient>[0] = {}) {
  render(<TicketDetailPage client={fakeClient(overrides)} repository={repository} number={12} now={now} />);
}

const failedClient = { ticket: async () => failedDetail, gates: async () => [failedGate] };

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
    // A loop over nothing proves nothing: the page has other panels, and each of them is below.
    expect(others.length).toBeGreaterThanOrEqual(3);
    for (const other of others) {
      expect(heading.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
    expect(document.getElementById("verdict")).not.toBeNull();
  });

  it("says in the response block the status of the requirement the question is about, from the verdict", async () => {
    page({
      question: async () => ({ ...question, about: "Guards parse" }),
      verdicts: async () => [verdicts[0]!],
      ticket: async () => ({ ...detail, workloads: [...detail.workloads, run("w-3", "gap", "blocked")] }),
    });
    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    await waitFor(() => expect(panel.querySelector(".in-response")).toHaveTextContent("Requirement 1, Guards parse, is not met."));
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

  it("shows the answer the agent recommends and sends exactly that text when the person says so", async () => {
    const reply = vi.fn(async () => replied);
    const user = userEvent.setup();
    page({ question: async () => question, reply });

    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    expect(within(panel).getByText(question.recommended!)).toBeInTheDocument();
    await user.click(within(panel).getByRole("button", { name: "Send this answer" }));

    expect(reply).toHaveBeenCalledExactlyOnceWith(repository, 12, question.recommended);
    expect(await screen.findByRole("status")).toHaveTextContent("Sent.");
  });

  it("puts the recommended answer in the box to be changed first, and sends what the person left there", async () => {
    const reply = vi.fn(async () => replied);
    const user = userEvent.setup();
    page({ question: async () => question, reply });

    await user.click(await screen.findByRole("button", { name: "Edit it first" }));
    const box = screen.getByRole("textbox", { name: "Your answer" });
    expect(box).toHaveValue(question.recommended);
    await user.type(box, " And keep a backup.");
    // Nothing is sent by editing: the person sends it.
    expect(reply).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Send answer" }));

    expect(reply).toHaveBeenCalledExactlyOnceWith(repository, 12, `${question.recommended} And keep a backup.`);
  });

  it("offers no recommended answer when the agent gave none, and the person can still write one", async () => {
    page({ question: async () => ({ ...question, recommended: null }) });
    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    expect(within(panel).queryByRole("button", { name: "Send this answer" })).toBeNull();
    expect(within(panel).queryByRole("button", { name: "Edit it first" })).toBeNull();
    expect(within(panel).getByRole("textbox", { name: "Your answer" })).toBeInTheDocument();
  });

  it("says which requirement the question is about, and links to it when the verdict has it", async () => {
    page({ question: async () => ({ ...question, about: "Guards parse" }) });
    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    expect(panel).toHaveTextContent("About the requirement");
    expect(panel).toHaveTextContent("Guards parse");
    const link = await within(panel).findByRole("link", { name: "See requirement 1" });
    expect(link).toHaveAttribute("href", "#req-1");
    expect(document.getElementById("req-1")).not.toBeNull();
  });

  it("says what the question is about without a link when no requirement of the verdict has that text, and says nothing when it is about none", async () => {
    const { unmount } = render(<TicketDetailPage client={fakeClient({ question: async () => question })} repository={repository} number={12} now={now} />);
    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    expect(panel).toHaveTextContent("Guards survive a restart");
    await screen.findByRole("region", { name: "Runs" });
    expect(within(panel).queryByRole("link", { name: /See requirement/ })).toBeNull();
    unmount();

    page({ question: async () => ({ ...question, about: null }) });
    expect(await screen.findByRole("region", { name: "Needs your answer" })).not.toHaveTextContent("About the requirement");
  });

  it("shows why a ticket failed, what the gate said, and what a person can do, from the ticket itself", async () => {
    const tickets = vi.fn(async () => []);
    page({ ...failedClient, tickets });

    const panel = await screen.findByRole("region", { name: "Failed at a gate: format-rust" });
    expect(panel).toHaveTextContent("The last 3 runs in a row stopped at this gate.");
    expect(panel).toHaveTextContent("the format-rust gate failed");
    expect(await within(panel).findByLabelText("Output of format-rust")).toHaveTextContent("cargo fmt --check exited with code 1");
    expect(panel).toHaveTextContent("7 earlier lines are left out.");
    expect(panel).toHaveTextContent("It exited with code 1.");
    expect(within(panel).getByRole("link", { name: /Open the branch/ })).toHaveAttribute("href", branch.url);
    expect(within(panel).getByRole("link", { name: /Open the pull request/ })).toHaveAttribute("href", failedDetail.pullRequest!.url);
    expect(within(panel).getByRole("link", { name: /Open the issue/ })).toHaveAttribute("href", detail.url);
    expect(within(panel).getByLabelText("Label command")).toHaveTextContent(`gh issue edit 12 --repo ${repository} --add-label heph:ready`);
    expect(within(panel).getByRole("button", { name: "Copy label command" })).toBeInTheDocument();
    // There is no one-click re-approval: it is the person's own act.
    expect(within(panel).queryByRole("button", { name: /run again/i })).toBeNull();
    // What a ticket needs comes with the ticket: the board is not read for it.
    expect(tickets).not.toHaveBeenCalled();
  });

  it("reads the gates of each run once for the whole page, and the panel shows what that read gave", async () => {
    const gates = vi.fn(async () => [failedGate]);
    page({ ...failedClient, gates });
    const panel = await screen.findByRole("region", { name: "Failed at a gate: format-rust" });
    expect(await within(panel).findByLabelText("Output of format-rust")).toBeInTheDocument();
    await screen.findByRole("region", { name: "Gates" });
    expect(gates).toHaveBeenCalledTimes(failedDetail.workloads.length);
  });

  it("says nothing of a reason or a branch the API did not give", async () => {
    page({
      ticket: async () => ({ ...failedDetail, needs: { ...failure, reason: null }, workloads: [run("w-1", "implementation", "failed", { failedGate: "format-rust" })] }),
      gates: async () => [failedGate],
    });
    const panel = await screen.findByRole("region", { name: "Failed at a gate: format-rust" });
    expect(panel).not.toHaveTextContent("the format-rust gate failed");
    expect(within(panel).queryByRole("link", { name: /Open the branch/ })).toBeNull();
    expect(within(panel).getByRole("link", { name: /Open the pull request/ })).toBeInTheDocument();
  });

  it("says when the gate's output was not kept", async () => {
    page({ ...failedClient, gates: async () => [{ ...failedGate, output: null }] });
    const panel = await screen.findByRole("region", { name: "Failed at a gate: format-rust" });
    expect(await within(panel).findByText("The gate's output was not kept.")).toBeInTheDocument();
  });

  it("names the step when the run stopped before any gate", async () => {
    page({
      ticket: async () => ({
        ...failedDetail,
        needs: { kind: "failure", step: "implementation", runs: 1, reason: "the agent ran out of turns" },
        workloads: [run("w-1", "implementation", "failed")],
      }),
    });
    const panel = await screen.findByRole("region", { name: "Failed: the implementation run" });
    expect(panel).toHaveTextContent("The last run of this step failed.");
    expect(panel).toHaveTextContent("the agent ran out of turns");
    expect(within(panel).getByRole("link", { name: "how it went" })).toHaveAttribute("href", "#history");
  });

  it("has no panel for a ticket that needs nothing", async () => {
    page();
    await screen.findByRole("region", { name: "Runs" });
    expect(document.querySelector(".needs-panel")).toBeNull();
  });

  it("has a panel for a cancelled ticket and for one judged and left open", async () => {
    const { unmount } = render(
      <TicketDetailPage client={fakeClient({ ticket: async () => ({ ...detail, needs: { kind: "cancelled" } }) })} repository={repository} number={12} now={now} />,
    );
    expect(await screen.findByRole("region", { name: "Cancelled: nothing is queued" })).toBeInTheDocument();
    unmount();

    const held: Verdict[] = verdicts;
    render(
      <TicketDetailPage
        client={fakeClient({ verdicts: async () => held, ticket: async () => ({ ...detail, needs: { kind: "verdict", verdict: "owed", holding: ["a day of soak"] } }) })}
        repository={repository}
        number={12}
        now={now}
      />,
    );
    const judged = await screen.findByRole("region", { name: "Judged: owed" });
    expect(judged).toHaveTextContent("a day of soak");
  });

  it("says a verdict that could not be judged could not be judged, not that it was judged", async () => {
    render(
      <TicketDetailPage
        client={fakeClient({
          verdicts: async () => verdicts,
          ticket: async () => ({ ...detail, needs: { kind: "verdict", verdict: "cannot_judge", holding: ["not checked: GitHub could not be read"] } }),
        })}
        repository={repository}
        number={12}
        now={now}
      />,
    );
    const panel = await screen.findByRole("region", { name: "Could not be judged" });
    expect(panel).toHaveTextContent("not checked: GitHub could not be read");
    expect(screen.queryByRole("region", { name: /Judged: cannot judge/ })).toBeNull();
  });
});

// A check is trusted once it is seen to fail on a planted violation: the panel left out, the
// output left out, the answer sent not the one recommended, the reply not sent.
describe("the checks on the panel fail when it is planted wrong", () => {
  const shows = async (overrides: Parameters<typeof fakeClient>[0]) => {
    const { unmount } = render(<TicketDetailPage client={fakeClient(overrides)} repository={repository} number={12} now={now} />);
    await screen.findByRole("region", { name: "Runs" });
    await new Promise((r) => setTimeout(r, 30));
    const found = document.querySelector(".needs-panel");
    unmount();
    return found !== null;
  };

  it("sees no panel when the ticket says it needs nothing, though a failure was planted in what the page was given", async () => {
    expect(await shows({ ...failedClient })).toBe(true);
    expect(await shows({ ...failedClient, ticket: async () => ({ ...failedDetail, needs: null }) })).toBe(false);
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

  // What the reply was given when the person pressed the button, or null when it was never called.
  const sentWhenPressed = async (asked: Question, button: string) => {
    const reply = vi.fn<Client["reply"]>(async () => replied);
    const user = userEvent.setup();
    const { unmount } = render(<TicketDetailPage client={fakeClient({ question: async () => asked, reply })} repository={repository} number={12} now={now} />);
    await user.click(await screen.findByRole("button", { name: button }));
    await screen.findByRole("region", { name: "Runs" });
    await new Promise((r) => setTimeout(r, 30));
    unmount();
    return reply.mock.calls.length === 0 ? null : reply.mock.calls[0]![2];
  };

  it("sees whether the answer sent is the recommended one", async () => {
    expect(await sentWhenPressed(question, "Send this answer")).toBe(question.recommended);
    // Planted: another text recommended, and what is sent is that one and not the first.
    const other = { ...question, recommended: "Use SQLite." };
    expect(await sentWhenPressed(other, "Send this answer")).not.toBe(question.recommended);
    expect(await sentWhenPressed(other, "Send this answer")).toBe("Use SQLite.");
  });

  it("sees whether a reply was sent at all: editing first sends nothing", async () => {
    expect(await sentWhenPressed(question, "Send this answer")).not.toBeNull();
    expect(await sentWhenPressed(question, "Edit it first")).toBeNull();
  });
});

describe("the panel for a pull request handed to a person", () => {
  const handedNeeds: Needs = {
    kind: "hand_over",
    text: "It was not revised: the checks print that the machine ran out of memory.",
    checks: ["preview"],
    answer: null,
  };
  const handedDetail: TicketDetail = {
    ...detail,
    pullRequest: { number: 14, url: "https://github.com/erinversfeldcodes/gazebolang/pull/14", state: "open" as const, checks: "failing" as const },
    needs: handedNeeds,
  };
  const handedClient = { ticket: async () => handedDetail };

  it("says what was handed over and why, which checks, and how to answer", async () => {
    page(handedClient);

    const panel = await screen.findByRole("region", { name: "Handed over to you" });
    expect(panel).toHaveTextContent("the checks print that the machine ran out of memory");
    expect(within(panel).getByText("preview")).toBeInTheDocument();
    expect(panel).toHaveTextContent("Confirm the explanation, or say it is wrong");
    expect(within(panel).getByRole("button", { name: "Confirm the explanation" })).toBeEnabled();
    // The pull request is open: it is one click away.
    expect(within(panel).getByRole("link", { name: /Open the pull request/ })).toHaveAttribute("href", expect.stringMatching(/\/pull\/14$/));
  });

  it("sends a confirmation with no reason, and says the pull request stays with the person", async () => {
    const answerHandOver = vi.fn<Client["answerHandOver"]>(async () => ({ answered: true, error: null }));
    const user = userEvent.setup();
    page({ ...handedClient, answerHandOver });

    await user.click(await screen.findByRole("button", { name: "Confirm the explanation" }));

    expect(answerHandOver).toHaveBeenCalledExactlyOnceWith(repository, 12, "confirm", "");
    expect(await screen.findByRole("status")).toHaveTextContent("Confirmed. The pull request is yours to act on.");
  });

  it("asks for a reason before it says the explanation is wrong, and sends it with the answer", async () => {
    const answerHandOver = vi.fn<Client["answerHandOver"]>(async () => ({ answered: true, error: null }));
    const user = userEvent.setup();
    page({ ...handedClient, answerHandOver });

    const wrong = await screen.findByRole("button", { name: "Say it is wrong" });
    expect(wrong).toBeDisabled();
    await user.type(screen.getByRole("textbox", { name: "Why it is wrong" }), "The job is small.");
    await user.click(wrong);

    expect(answerHandOver).toHaveBeenCalledExactlyOnceWith(repository, 12, "wrong", "The job is small.");
    expect(await screen.findByRole("status")).toHaveTextContent("The failing checks will be revised, with your reason in the run's instructions.");
  });

  it("shows the API's refusal and keeps the form for another try", async () => {
    const answerHandOver = vi.fn<Client["answerHandOver"]>(async () => ({ answered: false, error: "nothing was handed over on this ticket" }));
    const user = userEvent.setup();
    page({ ...handedClient, answerHandOver });

    await user.click(await screen.findByRole("button", { name: "Confirm the explanation" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("nothing was handed over on this ticket");
    expect(screen.getByRole("button", { name: "Confirm the explanation" })).toBeEnabled();
  });

  it("says who confirmed it, and still lets the person say it is wrong", async () => {
    const confirmed: Needs = { ...handedNeeds, answer: { answer: "confirm", reason: null, by: "octocat", at: "2026-11-20T11:00:00Z" } };
    page({ ticket: async () => ({ ...handedDetail, needs: confirmed }) });

    const panel = await screen.findByRole("region", { name: "Handed over to you" });
    expect(panel).toHaveTextContent("octocat confirmed this 40 min ago");
    expect(within(panel).getByRole("textbox", { name: "Why it is wrong" })).toBeInTheDocument();
  });

  it("is not shown for a ticket that needs nothing", async () => {
    page({ ticket: async () => ({ ...handedDetail, needs: null }) });
    await screen.findByRole("region", { name: "Runs" });
    expect(screen.queryByRole("region", { name: "Handed over to you" })).toBeNull();
  });
});
