import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { detail, fakeClient } from "./fixtures";
import { minutesAfter } from "./test-helpers";
import { TicketDetailPage } from "./views/TicketDetailPage";

const now = minutesAfter(300);

function page(over: Partial<typeof detail>) {
  render(<TicketDetailPage client={fakeClient({ ticket: async () => ({ ...detail, ...over }) })} repository="o/r" number={12} now={now} />);
}

describe("the tickets a ticket's runs proposed", () => {
  it("are listed on the ticket's page with where each is, and say that none is worked until approved", async () => {
    page({
      followUps: [
        { title: "The retry loop spins on an empty token", number: 501, url: "https://github.com/o/r/issues/501", askedFor: [] },
        { title: "A second gap", number: 502, url: "https://github.com/o/r/issues/502", askedFor: ["heph:ready"] },
      ],
    });

    const panel = await screen.findByRole("region", { name: "Proposed follow-up tickets" });
    const items = within(within(panel).getByRole("list", { name: "Tickets proposed from this ticket" })).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(within(items[0]!).getByRole("link", { name: "#501" })).toHaveAttribute("href", "https://github.com/o/r/issues/501");
    expect(items[0]).toHaveTextContent("The retry loop spins on an empty token");
    expect(items[1]).toHaveTextContent("asked for heph:ready; filed without it");
    expect(panel).toHaveTextContent("Nothing runs one until a person approves it");
  });

  it("are not a panel for a ticket whose runs proposed nothing", async () => {
    page({ followUps: [] });

    await screen.findByRole("heading", { name: "Teach the parser about guards" });
    expect(screen.queryByRole("region", { name: "Proposed follow-up tickets" })).toBeNull();
  });
});
