import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { detail, fakeClient } from "./fixtures";
import { minutesAfter } from "./test-helpers";
import { TicketDetailPage } from "./views/TicketDetailPage";

const now = minutesAfter(300);

function page(over: Partial<typeof detail>) {
  render(<TicketDetailPage client={fakeClient({ ticket: async () => ({ ...detail, ...over }) })} repository="o/r" number={12} now={now} />);
}

describe("the paths a ticket may change", () => {
  it("are listed on the ticket's page, each as it was named, with what happens to a change outside them", async () => {
    page({ paths: ["src/auth/**", "docs/*.md", "README.md"] });

    const panel = await screen.findByRole("region", { name: "Paths it may change" });
    const list = within(panel).getByRole("list", { name: "Paths this ticket may change" });
    expect(within(list).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["src/auth/**", "docs/*.md", "README.md"]);
    expect(panel).toHaveTextContent("refused before the push");
    expect(panel).toHaveTextContent("widen the list or ask for a smaller change");
    expect(within(panel).queryByText("Held back:")).toBeNull();
  });

  it("say which ticket holds the path and which patterns collide when the ticket waits on it", async () => {
    const held = "waits for #41, which is running and may change src/auth/**; this ticket may change src/a*, which could be the same files";
    page({ paths: ["src/a*"], held });

    const panel = await screen.findByRole("region", { name: "Paths it may change" });
    expect(within(panel).getByRole("status")).toHaveTextContent(`Held back: ${held}`);
  });

  it("are not a panel for a ticket that names none and is held by nothing, which is not limited", async () => {
    page({ paths: [], held: null });

    await screen.findByRole("heading", { name: "Teach the parser about guards" });
    expect(screen.queryByRole("region", { name: "Paths it may change" })).toBeNull();
  });

  it("say what holds a ticket that names none, and that it is not limited", async () => {
    page({ paths: [], held: "waits for #5" });

    const panel = await screen.findByRole("region", { name: "Paths it may change" });
    expect(panel).toHaveTextContent("names no paths, so its change is not limited");
    expect(within(panel).getByRole("status")).toHaveTextContent("Held back: waits for #5");
  });
});
