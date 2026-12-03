import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Finding } from "./api";
import { when } from "./format";
import { fakeClient } from "./fixtures";
import { TicketDetailPage } from "./views/TicketDetailPage";

const finding = (key: string, title: string, over: Partial<Finding> = {}): Finding => ({
  workload: "w1",
  key,
  source: "before the push",
  lens: "rust",
  round: 1,
  title,
  severity: "P1",
  location: "src/a.rs:4",
  evidence: "it shows",
  revision: "change it",
  outcome: null,
  saidBy: null,
  wrong: null,
  ...over,
});

function page(findings: readonly Finding[], over: Parameters<typeof fakeClient>[0] = {}) {
  render(<TicketDetailPage client={fakeClient({ findings: async () => findings, ...over })} repository="o/r" number={12} />);
}

const panel = async () => within(await screen.findByRole("region", { name: "Findings" }));

describe("the findings panel on the ticket page", () => {
  it("lists each finding with its lens, round, place, text and what became of it", async () => {
    page([
      finding("a", "an unchecked unwrap", { outcome: "fixed", saidBy: "the next reading" }),
      finding("b", "a clone in a loop", { round: 2, source: "review" }),
    ]);

    const list = await panel();
    const first = (await list.findByText("an unchecked unwrap")).closest("li") as HTMLElement;
    expect(first).toHaveTextContent("rust, round 1, before the push");
    expect(first).toHaveTextContent("src/a.rs:4");
    expect(first).toHaveTextContent("Fixed, by the next reading");
    const second = (await list.findByText("a clone in a loop")).closest("li") as HTMLElement;
    expect(second).toHaveTextContent("round 2, review");
    expect(second).toHaveTextContent("Not yet read again");
  });

  it("shows how severe each finding is and what change the lens asked for", async () => {
    page([finding("a", "an unchecked unwrap", { severity: "P1", revision: "return the error" }), finding("b", "a clone", { severity: null, revision: null })]);

    const list = await panel();
    const first = (await list.findByText("an unchecked unwrap")).closest("li") as HTMLElement;
    expect(first).toHaveTextContent("Severity P1");
    expect(first).toHaveTextContent("Asked to change: return the error");
    const second = list.getByText("a clone").closest("li") as HTMLElement;
    expect(second).not.toHaveTextContent("Severity");
    expect(second).not.toHaveTextContent("Asked to change");
  });

  it("says when a finding was marked wrong, and takes the mark back", async () => {
    const at = "2026-12-01T10:00:00Z";
    const mark = vi.fn(async () => ({ ok: true as const, value: null }));
    page([finding("a", "an unchecked unwrap", { wrong: { by: "octocat", at } })], { markFinding: mark });

    const list = await panel();
    expect((await list.findByText("an unchecked unwrap")).closest("li")).toHaveTextContent(`Marked wrong by octocat, ${when(at)}`);
    await userEvent.click(list.getByRole("button", { name: "Take back: an unchecked unwrap" }));

    expect(mark).toHaveBeenCalledExactlyOnceWith("w1", "a", false);
    expect(await list.findByText("Taken back.")).toBeInTheDocument();
  });

  it("says in its own word what a later reading made of each finding", async () => {
    page([
      finding("a", "fixed one", { outcome: "fixed", saidBy: "the next review" }),
      finding("b", "rejected one", { outcome: "rejected", saidBy: "the next review" }),
    ]);

    const list = await panel();
    expect((await list.findByText("fixed one")).closest("li")).toHaveTextContent("Fixed, by the next review.");
    const rejected = list.getByText("rejected one").closest("li");
    expect(rejected).toHaveTextContent("Rejected, by the next review.");
    expect(rejected).not.toHaveTextContent("Raised again");
  });

  it("says when there are none", async () => {
    page([]);

    expect(await (await panel()).findByText("No lens has found anything on this ticket.")).toBeInTheDocument();
  });

  it("marks a finding wrong by keyboard, says who did, and reads the list again", async () => {
    let current = [finding("a", "an unchecked unwrap")];
    const mark = vi.fn(async () => {
      current = [finding("a", "an unchecked unwrap", { wrong: { by: "octocat", at: "2026-12-01T10:00:00Z" } })];
      return { ok: true as const, value: null };
    });
    page(current, { findings: async () => current, markFinding: mark });

    const list = await panel();
    const button = await list.findByRole("button", { name: "Mark wrong: an unchecked unwrap" });
    button.focus();
    await userEvent.keyboard("{Enter}");

    expect(mark).toHaveBeenCalledWith("w1", "a", true);
    expect(await list.findByText(/Marked wrong by octocat/)).toBeInTheDocument();
    expect(list.getByText("Marked wrong.")).toBeInTheDocument();
    expect(list.getByRole("button", { name: "Take back: an unchecked unwrap" })).toBeInTheDocument();
  });

  it("shows why a mark was refused", async () => {
    const mark = vi.fn(async () => ({ ok: false as const, error: "Your session cannot make this change: sign in again." }));
    page([finding("a", "an unchecked unwrap")], { markFinding: mark });

    await userEvent.click(await (await panel()).findByRole("button", { name: /Mark wrong/ }));

    expect(await screen.findByText(/sign in again/)).toBeInTheDocument();
  });
});
