import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiError, type ReplyResult } from "./api";
import { days, detail, fakeClient, question, replied, summary } from "./fixtures";
import { SpendPage } from "./views/SpendPage";
import { BoardPage } from "./views/BoardPage";
import { TicketDetailPage } from "./views/TicketDetailPage";
import { TicketListPage } from "./views/TicketListPage";

const forever = () => new Promise<never>(() => undefined);

describe("the ticket list", () => {
  it("lists each ticket with its title, its latest run and how many runs it has had", async () => {
    render(<TicketListPage client={fakeClient()} />);

    const row = await screen.findByRole("row", { name: /Teach the parser about guards/ });
    expect(within(row).getByRole("link", { name: "Teach the parser about guards" })).toHaveAttribute(
      "href",
      "/tickets/erinversfeldcodes/gazebolang/12",
    );
    expect(within(row).getByText("erinversfeldcodes/gazebolang #12")).toBeInTheDocument();
    expect(within(row).getByText("review")).toBeInTheDocument();
    expect(within(row).getByText("running")).toBeInTheDocument();
    expect(within(row).getByText("2")).toBeInTheDocument();
  });

  it("names a ticket by its number when it has no title", async () => {
    render(<TicketListPage client={fakeClient({ tickets: async () => [{ ...summary, title: null }] })} />);

    expect(await screen.findByRole("link", { name: "#12" })).toBeInTheDocument();
  });

  it("says when there are no tickets", async () => {
    render(<TicketListPage client={fakeClient({ tickets: async () => [] })} />);

    expect(await screen.findByText("No ticket has had a run yet.")).toBeInTheDocument();
  });

  it("says it is loading, and says so when it fails", async () => {
    const { unmount } = render(<TicketListPage client={fakeClient({ tickets: forever })} />);
    expect(screen.getByText("Loading")).toBeInTheDocument();
    unmount();

    render(<TicketListPage client={fakeClient({ tickets: async () => Promise.reject(new ApiError(500, "x")) })} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
  });

  it("offers the sign-in when the session has ended", async () => {
    render(<TicketListPage client={fakeClient({ tickets: async () => Promise.reject(new ApiError(401, "x")) })} />);

    expect(await screen.findByRole("link", { name: "Sign in with GitHub" })).toHaveAttribute("href", "/auth/login");
  });
});

describe("a ticket", () => {
  it("shows its runs with their state and kind, who approved, and what it spent", async () => {
    render(<TicketDetailPage client={fakeClient()} repository="erinversfeldcodes/gazebolang" number={12} />);

    expect(await screen.findByRole("heading", { name: /Teach the parser about guards/ })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /On GitHub/ })).toHaveAttribute("href", detail.url);

    const runs = within(screen.getByRole("region", { name: "Runs" })).getAllByRole("row").slice(1);
    expect(runs).toHaveLength(2);
    expect(within(runs[0]!).getByText("implementation")).toBeInTheDocument();
    expect(within(runs[0]!).getByText("finished")).toBeInTheDocument();
    expect(within(runs[0]!).getByText("octocat")).toBeInTheDocument();
    expect(within(runs[1]!).getByText("running")).toBeInTheDocument();

    const spend = screen.getByRole("region", { name: "Where the spend went" });
    expect(spend).toHaveTextContent("$1.50 and 12,345 tokens over 2 steps");
    expect(within(within(spend).getByRole("list", { name: "Dollars by step" })).getAllByRole("listitem")[0]).toHaveTextContent("Implementation$1.25 10k");
  });

  it("says when there is no such ticket", async () => {
    render(<TicketDetailPage client={fakeClient({ ticket: async () => null })} repository="o/r" number={1} />);

    expect(await screen.findByText("No run has been made for this ticket.")).toBeInTheDocument();
  });

  it("asks for the ticket it was given", async () => {
    const asked: Array<[string, number]> = [];
    render(
      <TicketDetailPage
        client={fakeClient({
          ticket: async (repository, number) => {
            asked.push([repository, number]);
            return detail;
          },
        })}
        repository="o/r"
        number={9}
      />,
    );

    await screen.findByRole("heading", { level: 2 });
    expect(asked).toEqual([["o/r", 9]]);
  });

  it("reads nothing of what the agent said until a person asks for a run's words", async () => {
    const agentText = vi.fn(async () => ({ account: "It is in a.ex.", question: null, diagnosis: null, findings: [] }));
    render(
      <TicketDetailPage
        client={fakeClient({ agentText })}
        repository="erinversfeldcodes/gazebolang"
        number={12}
      />,
    );

    await screen.findByRole("heading", { level: 2 });
    expect(agentText).not.toHaveBeenCalled();
    expect(screen.queryByText("It is in a.ex.")).not.toBeInTheDocument();

    await userEvent.click(await screen.findByRole("button", { name: /^Implemented/ }));
    const run = screen.getByRole("group", { name: /implementation/ });
    expect(run).toHaveAttribute("id", "run-w-1");
    await userEvent.click(within(run).getByRole("button", { name: "Read what the agent said" }));

    expect(await within(run).findByText("It is in a.ex.")).toBeInTheDocument();
    expect(agentText).toHaveBeenCalledExactlyOnceWith("w-1");
  });

  it("shows a run's question as well as its account, as text and not as markup", async () => {
    const client = fakeClient({
      agentText: async () => ({ account: "<b>bold</b> account", question: "Which database?", diagnosis: null, findings: [] }),
    });
    render(<TicketDetailPage client={client} repository="erinversfeldcodes/gazebolang" number={12} />);

    await userEvent.click(await screen.findByRole("button", { name: /^Implemented/ }));
    const run = await screen.findByRole("group", { name: /implementation/ });
    await userEvent.click(within(run).getByRole("button", { name: "Read what the agent said" }));

    expect(await within(run).findByText("<b>bold</b> account")).toBeInTheDocument();
    expect(within(run).getByText("Which database?")).toBeInTheDocument();
    expect(within(run).getByText("The agent's account")).toBeInTheDocument();
    expect(within(run).getByText("The agent's question")).toBeInTheDocument();
  });

  it("shows what stopped a run and what it says of each finding, as text", async () => {
    const client = fakeClient({
      agentText: async () => ({
        account: null,
        question: null,
        diagnosis: "The <i>suite</i> never finished.",
        findings: [
          { finding: "spec review: Item 4", changed: "added the step", evidence: "test x passes", cannot: "" },
          { finding: "rust review: An error is swallowed", changed: "", evidence: "", cannot: "the ticket forbids it" },
        ],
      }),
    });
    render(<TicketDetailPage client={client} repository="erinversfeldcodes/gazebolang" number={12} />);

    await userEvent.click(await screen.findByRole("button", { name: /^Implemented/ }));
    const run = await screen.findByRole("group", { name: /implementation/ });
    await userEvent.click(within(run).getByRole("button", { name: "Read what the agent said" }));

    expect(await within(run).findByText("The <i>suite</i> never finished.")).toBeInTheDocument();
    expect(within(run).getByText("What stopped the run")).toBeInTheDocument();
    const answers = within(run).getByRole("list", { name: "What it says of each finding" });
    const [met, unmet] = within(answers).getAllByRole("listitem");
    expect(met).toHaveTextContent("spec review: Item 4");
    expect(met).toHaveTextContent("Changed: added the step");
    expect(met).toHaveTextContent("Shown by: test x passes");
    expect(unmet).toHaveTextContent("Cannot be met: the ticket forbids it");
    expect(within(run).queryByText("The agent said nothing in this run.")).not.toBeInTheDocument();
  });

  it("says when a run said nothing and asked nothing", async () => {
    render(
      <TicketDetailPage
        client={fakeClient({ agentText: async () => ({ account: null, question: null, diagnosis: null, findings: [] }) })}
        repository="erinversfeldcodes/gazebolang"
        number={12}
      />,
    );

    await userEvent.click(await screen.findByRole("button", { name: /^Implemented/ }));
    const run = await screen.findByRole("group", { name: /implementation/ });
    await userEvent.click(within(run).getByRole("button", { name: "Read what the agent said" }));

    expect(await within(run).findByText("The agent said nothing in this run.")).toBeInTheDocument();
  });

  it("says when the words could not be read, without hiding the rest of the page", async () => {
    render(
      <TicketDetailPage
        client={fakeClient({
          agentText: async () => {
            throw new ApiError(500, "boom");
          },
        })}
        repository="erinversfeldcodes/gazebolang"
        number={12}
      />,
    );

    await userEvent.click(await screen.findByRole("button", { name: /^Implemented/ }));
    const run = await screen.findByRole("group", { name: /implementation/ });
    await userEvent.click(within(run).getByRole("button", { name: "Read what the agent said" }));

    expect(await within(run).findByRole("alert")).toHaveTextContent("could not be read");
    expect(screen.getByRole("region", { name: "Where the spend went" })).toBeInTheDocument();
  });

});

describe("spend", () => {
  it("lists each day's spend for the repository chosen", async () => {
    const asked: Array<[string, number]> = [];
    render(
      <SpendPage
        client={fakeClient({
          spendDays: async (repository, count) => {
            asked.push([repository, count]);
            return days;
          },
        })}
        repository="erinversfeldcodes/gazebolang"
      />,
    );

    expect(await screen.findByRole("row", { name: /2026-11-19/ })).toHaveTextContent("$1.25 and 10,345 tokens");
    expect(screen.getByRole("row", { name: /2026-11-20/ })).toHaveTextContent("$0.25 and 2,000 tokens");
    expect(asked).toEqual([["erinversfeldcodes/gazebolang", 14]]);
  });

  it("asks which repository when none is chosen, from those that have tickets", async () => {
    render(<SpendPage client={fakeClient()} repository={null} />);

    expect(await screen.findByRole("link", { name: "erinversfeldcodes/gazebolang" })).toHaveAttribute(
      "href",
      "/spend?repository=erinversfeldcodes%2Fgazebolang",
    );
  });

  it("says when nothing was spent in the period", async () => {
    render(<SpendPage client={fakeClient({ spendDays: async () => [] })} repository="o/r" />);

    expect(await screen.findByText("Nothing was spent in the last 14 days.")).toBeInTheDocument();
  });
});

describe("a question waiting for a person", () => {
  it("shows the question on the ticket page as text, and not as markup", async () => {
    const asked = { ...question, question: "Use <b>Postgres</b>?\nOr SQLite?" };
    render(<TicketDetailPage client={fakeClient({ question: async () => asked })} repository="o/r" number={12} />);

    const panel = await screen.findByRole("region", { name: "Needs your answer" });
    expect(panel).toHaveTextContent("Use <b>Postgres</b>?");
    expect(panel.querySelector("b")).toBeNull();
  });

  it("shows the answer already given beside a question that is asked again, as text", async () => {
    const asked = { ...question, earlierAnswer: "Use <b>Postgres</b>." };
    render(<TicketDetailPage client={fakeClient({ question: async () => asked })} repository="o/r" number={12} />);

    expect(await screen.findByText("Use <b>Postgres</b>.")).toBeInTheDocument();
    expect(screen.getByText(/answered before/)).toBeInTheDocument();
  });

  it("shows no earlier answer for a question not asked before", async () => {
    render(<TicketDetailPage client={fakeClient({ question: async () => question })} repository="o/r" number={12} />);

    await screen.findByText(question.question);
    expect(screen.queryByText(/answered before/)).not.toBeInTheDocument();
  });

  it("shows no question, and no reply box, when none waits", async () => {
    render(<TicketDetailPage client={fakeClient()} repository="o/r" number={12} />);

    await screen.findByRole("region", { name: "Runs" });
    expect(screen.queryByRole("region", { name: "Needs your answer" })).toBeNull();
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("does not send an empty reply", async () => {
    render(<TicketDetailPage client={fakeClient({ question: async () => question })} repository="o/r" number={12} />);

    expect(await screen.findByRole("button", { name: "Send answer" })).toBeDisabled();
  });

  it("sends the reply and says it was commented and approved as them", async () => {
    const reply = vi.fn(async () => replied);
    const user = userEvent.setup();
    render(
      <TicketDetailPage client={fakeClient({ question: async () => question, reply })} repository="o/r" number={12} />,
    );

    await user.type(await screen.findByRole("textbox", { name: "Your answer" }), "Use Postgres.");
    await user.click(screen.getByRole("button", { name: "Send answer" }));

    expect(reply).toHaveBeenCalledExactlyOnceWith("erinversfeldcodes/gazebolang", 12, "Use Postgres.");
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Your answer was posted on the ticket, and you approved it again as yourself.",
    );
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("sends once however many times the button is pressed while it is sending", async () => {
    let finish: (result: ReplyResult) => void = () => undefined;
    const reply = vi.fn(() => new Promise<ReplyResult>((resolve) => (finish = resolve)));
    const user = userEvent.setup();
    render(
      <TicketDetailPage client={fakeClient({ question: async () => question, reply })} repository="o/r" number={12} />,
    );

    await user.type(await screen.findByRole("textbox", { name: "Your answer" }), "Yes");
    await user.click(screen.getByRole("button", { name: "Send answer" }));
    await user.click(screen.getByRole("button", { name: "Sending" }));

    expect(reply).toHaveBeenCalledTimes(1);
    finish(replied);
    await screen.findByRole("status");
  });

  it("says nothing was sent when the person may not write, and keeps what they typed", async () => {
    const refused: ReplyResult = {
      commented: false,
      approved: false,
      error: "you need write access to this repository to answer; nothing was sent",
    };
    const user = userEvent.setup();
    render(
      <TicketDetailPage
        client={fakeClient({ question: async () => question, reply: async () => refused })}
        repository="o/r"
        number={12}
      />,
    );

    await user.type(await screen.findByRole("textbox", { name: "Your answer" }), "Use Postgres.");
    await user.click(screen.getByRole("button", { name: "Send answer" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("you need write access");
    expect(screen.getByRole("textbox", { name: "Your answer" })).toHaveValue("Use Postgres.");
  });

  it("says that the comment was made and the approval was not, when only that half went", async () => {
    const half: ReplyResult = { commented: true, approved: false, error: "GitHub refused the approval" };
    const user = userEvent.setup();
    render(
      <TicketDetailPage
        client={fakeClient({ question: async () => question, reply: async () => half })}
        repository="o/r"
        number={12}
      />,
    );

    await user.type(await screen.findByRole("textbox", { name: "Your answer" }), "x");
    await user.click(screen.getByRole("button", { name: "Send answer" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Your comment was posted but the ticket is not approved");
  });

  it("is quiet when the question cannot be read: the rest of the page still shows", async () => {
    render(
      <TicketDetailPage
        client={fakeClient({ question: async () => Promise.reject(new ApiError(500, "x")) })}
        repository="o/r"
        number={12}
      />,
    );

    expect(await screen.findByRole("region", { name: "Runs" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox")).toBeNull();
  });
});

describe("the board", () => {
  const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  const at = (state: string, minutes: number) => ({ id: "w", kind: "implementation", state, at: ago(minutes) });
  const runs = (state: string) => [{ kind: "implementation", state, lens: null, at: ago(10), failedGate: null, verdict: null }];
  const inFlight = { ...summary, number: 13, title: "Moving one", latest: at("running", 10), runs: runs("running") };
  const asking = {
    ...summary,
    number: 14,
    title: "Asked one",
    latest: at("blocked", 40),
    runs: runs("blocked"),
    needs: { kind: "question" as const, text: "Which database should the guards be stored in?" },
  };
  const broken = {
    ...summary,
    number: 15,
    title: "Failed one",
    workloads: 3,
    latest: at("failed", 120),
    runs: runs("failed"),
    needs: { kind: "failure" as const, step: "format-rust", runs: 3 },
  };
  const shipped = {
    ...summary,
    number: 5,
    title: "Other repo",
    repository: "o/other",
    settledAt: ago(60),
    latest: at("completed", 90),
    pullRequest: { number: 9, url: "https://example.test/9", state: "merged" as const, checks: "passing" as const },
  };
  const rows = [inFlight, asking, broken, shipped];
  const row = (name: string) => screen.getByRole("link", { name }).closest("li") as HTMLElement;

  it("groups rows by what they ask of a person, and shows no group that is empty", async () => {
    render(<BoardPage client={fakeClient({ tickets: async () => rows })} />);

    const needs = await screen.findByRole("region", { name: "Needs you" });
    expect(within(needs).getAllByRole("link", { name: /one$/ }).map((l) => l.textContent)).toEqual(["Asked one", "Failed one"]);
    expect(within(screen.getByRole("region", { name: "In flight" })).getByRole("link", { name: "Moving one" })).toBeInTheDocument();
    expect(within(screen.getByRole("region", { name: "Shipped this week" })).getByRole("link", { name: "Other repo" })).toHaveAttribute(
      "href",
      "/tickets/o/other/5",
    );
  });

  it("says each row's state in the ticket's words, and a shipped ticket whose last run failed as shipped", async () => {
    const shippedAfterFailure = {
      ...shipped,
      number: 6,
      title: "Shipped though it failed",
      settledAt: null,
      latest: at("failed", 30),
      runs: [...runs("completed"), { kind: "completeness", state: "failed", lens: null, at: ago(5), failedGate: null, verdict: null }],
    };
    const reviewsQueued = {
      ...inFlight,
      number: 7,
      title: "Reviews queued",
      latest: at("queued", 3),
      waiting: { since: ago(3), approvedBy: "octocat", noWorker: false },
      pullRequest: { number: 8, url: "https://example.test/8", state: "open" as const, checks: "pending" as const },
      runs: [...runs("completed"), { kind: "review", state: "queued", lens: "spec", at: ago(3), failedGate: null, verdict: null }],
    };
    render(<BoardPage client={fakeClient({ tickets: async () => [...rows, shippedAfterFailure, reviewsQueued] })} />);

    await screen.findByRole("link", { name: "Moving one" });
    const word = (name: string) => row(name).querySelector(".where .state")?.textContent;
    expect(word("Asked one")).toBe("needs you");
    expect(word("Moving one")).toBe("in flight");
    expect(word("Other repo")).toBe("shipped");
    expect(word("Shipped though it failed")).toBe("shipped");
    expect(word("Reviews queued")).toBe("in flight");
  });

  it("shows no group with nothing in it", async () => {
    render(<BoardPage client={fakeClient({ tickets: async () => [inFlight] })} />);

    await screen.findByRole("region", { name: "In flight" });
    expect(screen.queryByRole("region", { name: "Needs you" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Shipped this week" })).toBeNull();
  });

  it("shows a question's text, and a failure's step and what was tried, on the row", async () => {
    render(<BoardPage client={fakeClient({ tickets: async () => rows })} />);

    await screen.findByRole("link", { name: "Asked one" });
    expect(row("Asked one")).toHaveTextContent("Asks: \u201cWhich database should the guards be stored in?\u201d");
    expect(row("Failed one")).toHaveTextContent("Failed: format-rust on all 3 runs. Fix it, or run it again.");
    expect(row("Moving one")).not.toHaveTextContent(/Asks:|Failed:/);
  });

  it("shows the count against the limit, why a ticket is held, and a verdict that waits on a person", async () => {
    const held = { ...inFlight, number: 21, title: "Held one", held: "held at the limit: open 3/3" };
    const judged = { ...inFlight, number: 22, title: "Judged one", needs: { kind: "verdict" as const, verdict: "owed" as const, holding: ["owed: a day of soak"] } };
    const client = fakeClient({
      tickets: async () => [held, judged],
      schedule: async () => ({ open: 3, limit: 3, inFlight: 2, needsYou: 1 }),
    });
    render(<BoardPage client={client} />);

    expect(await screen.findByText("Open 3/3 (2 in flight, 1 needs you)")).toBeInTheDocument();
    expect(row("Held one")).toHaveTextContent("held at the limit: open 3/3");
    expect(row("Judged one")).toHaveTextContent(
      "Judged: owed. A person decides whether it closes. It stays open: owed: a day of soak.",
    );
    expect(within(screen.getByRole("region", { name: "Needs you" })).getByRole("link", { name: "Judged one" })).toBeInTheDocument();
  });

  it("fails the check on a row's question when the text is left out", async () => {
    const shows = () => row("Asked one").textContent?.includes("Which database should the guards be stored in?") ?? false;
    const { unmount } = render(<BoardPage client={fakeClient({ tickets: async () => [asking] })} />);
    await screen.findByRole("link", { name: "Asked one" });
    expect(shows()).toBe(true);
    unmount();

    // Planted: the same ticket, with its question dropped on the way to the row.
    render(<BoardPage client={fakeClient({ tickets: async () => [{ ...asking, needs: null }] })} />);
    await screen.findByRole("link", { name: "Asked one" });
    expect(shows()).toBe(false);
  });

  it("gives each row its repository, number and last event, its track, pull request, cost and runs", async () => {
    render(<BoardPage client={fakeClient({ tickets: async () => rows })} />);

    await screen.findByRole("link", { name: "Moving one" });
    const moving = row("Moving one");
    expect(moving).toHaveTextContent("erinversfeldcodes/gazebolang #13 \u00b7 started 10 min ago");
    expect(moving).toHaveTextContent("Implementing");
    expect(moving).toHaveTextContent("no PR yet");
    expect(moving).toHaveTextContent("$1.50");
    expect(moving).toHaveTextContent("2 runs");
    expect([...moving.querySelectorAll(".track li")].map((i) => i.getAttribute("data-state"))).toEqual(["now", "todo", "todo", "todo", "todo", "todo"]);
    expect(within(row("Other repo")).getByRole("link", { name: /#9/ })).toHaveAttribute("href", "https://example.test/9");
    expect([...row("Failed one").querySelectorAll(".track li")].map((i) => i.getAttribute("data-state"))).toEqual(["bad", "todo", "todo", "todo", "todo", "todo"]);
  });

  it("labels each segment of the track for assistive technology, and marks the current one", async () => {
    render(<BoardPage client={fakeClient({ tickets: async () => rows })} />);
    await screen.findByRole("link", { name: "Moving one" });
    const segments = within(row("Moving one")).getAllByRole("listitem");
    expect(segments.map((s) => s.getAttribute("aria-label"))).toEqual([
      "Run: in progress", "Gates: not yet", "Review: not yet", "CI: not yet", "Merged: not yet", "Judged: not yet",
    ]);
    expect(segments.map((s) => s.getAttribute("aria-current"))).toEqual(["step", null, null, null, null, null]);
    segments[0]!.focus();
    expect(segments[0]).toHaveFocus();
  });

  it("says when there is nothing, loading, and failure like the other pages", async () => {
    const { unmount } = render(<BoardPage client={fakeClient({ tickets: async () => [] })} />);
    expect(await screen.findByText("No ticket is waiting or has had a run yet.")).toBeInTheDocument();
    unmount();

    render(<BoardPage client={fakeClient({ tickets: async () => Promise.reject(new ApiError(500, "x")) })} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
  });
});

describe("a ticket's runs", () => {
  it("each open the run's own page", async () => {
    render(<TicketDetailPage client={fakeClient()} repository="erinversfeldcodes/gazebolang" number={12} />);

    expect(await screen.findByRole("link", { name: "implementation" })).toHaveAttribute("href", "/runs/w-1");
  });
});
