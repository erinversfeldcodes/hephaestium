import { render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { createClient } from "./api";
import { alerts, fakeClient, slo } from "./fixtures";
import { parseRoute } from "./route";
import { budgetWords, meterValue, statusWords, valueWords } from "./slo";
import { HealthPage } from "./views/HealthPage";

const indicator = (key: string) => slo.indicators.find((i) => i.key === key)!;

describe("the words of an indicator", () => {
  it("shows a share as a percent, spend in dollars, and no figure where there is none", () => {
    expect(valueWords(indicator("delivery"))).toBe("72.7%");
    expect(valueWords(indicator("spend"))).toBe("$6.50 for each ticket");
    expect(valueWords(indicator("availability"))).toBe("unknown");
  });

  it("says what is left of a budget in its own unit, and how far over once burnt", () => {
    expect(budgetWords(indicator("merge").budget)).toBe("50% left: 1 tickets of 2 tickets used");
    expect(budgetWords(indicator("waste").budget)).toBe("burnt: 2.0 hours of 1.8 hours used, over by 0.3 hours");
    expect(budgetWords(indicator("spend").budget)).toBe("35% left: $65.00 of $100.00 used");
    expect(budgetWords(null)).toContain("nothing is measured");
  });

  it("states the status as words, so that it does not rest on colour", () => {
    expect([statusWords("ok"), statusWords("burnt"), statusWords("unknown")]).toEqual(["Within budget", "Budget burnt", "Unknown"]);
  });

  it("fills a meter from none to all of the budget, and never below none", () => {
    expect(meterValue(indicator("waste").budget!)).toBe(0);
    expect(meterValue(indicator("merge").budget!)).toBe(0.5);
  });
});

describe("the health page", () => {
  it("shows each indicator over the stated window, with its objective, budget, sample and status", async () => {
    render(<HealthPage client={fakeClient()} days={null} />);

    const delivering = await screen.findByRole("article", { name: "Runs delivering" });
    expect(within(delivering).getByText("Budget burnt")).toBeInTheDocument();
    expect(within(delivering).getByText("At least 80% of those runs deliver.")).toBeInTheDocument();
    expect(within(delivering).getByText("11 runs")).toBeInTheDocument();
    expect(within(delivering).getByText("72.7%")).toBeInTheDocument();
    expect(within(delivering).getByText(/the last 28 days, to/)).toBeInTheDocument();
    expect(within(delivering).getByText("3 runs timed out")).toBeInTheDocument();
    expect(within(delivering).getByRole("link", { name: "erinversfeldcodes/gazebolang#12" })).toHaveAttribute(
      "href",
      "/tickets/erinversfeldcodes/gazebolang/12",
    );
  });

  it("says why an indicator is unknown, and shows no figure and no budget meter for it", async () => {
    render(<HealthPage client={fakeClient()} days={null} />);

    const availability = await screen.findByRole("article", { name: "Control plane availability" });
    expect(within(availability).getByText(/Unknown: the control plane has been watched for 5 hours/)).toBeInTheDocument();
    expect(within(availability).queryByRole("meter")).toBeNull();
    expect(within(availability).getByText("unknown")).toBeInTheDocument();
  });

  it("says what each cannot know, and what it measures", async () => {
    render(<HealthPage client={fakeClient()} days={null} />);

    const availability = await screen.findByRole("article", { name: "Control plane availability" });
    expect(within(availability).getByText(/could not be reached from outside counts as available/)).toBeInTheDocument();
    expect(within(availability).getByText("The share of five-minute marks present.")).toBeInTheDocument();
  });

  it("asks for the days its address named, and for the control plane's own window when it named none", async () => {
    const slo = vi.fn(async () => (await fakeClient().slo(null)));
    render(<HealthPage client={fakeClient({ slo })} days={7} />);
    await screen.findByRole("article", { name: "Runs delivering" });
    expect(slo).toHaveBeenCalledWith(7);

    const own = vi.fn(async () => (await fakeClient().slo(null)));
    render(<HealthPage client={fakeClient({ slo: own })} days={null} />);
    await screen.findAllByRole("article", { name: "Runs delivering" });
    expect(own).toHaveBeenCalledWith(null);
  });

  it("is the page at /health, over the days that are asked for within what the control plane allows", () => {
    expect(parseRoute("/health", "")).toEqual({ page: "health", days: null });
    expect(parseRoute("/health", "?days=7")).toEqual({ page: "health", days: 7 });
    for (const bad of ["?days=0", "?days=91", "?days=x", "?days=1.5"]) {
      expect(parseRoute("/health", bad)).toEqual({ page: "health", days: null });
    }
    expect(parseRoute("/health/x", "")).toEqual({ page: "not-found" });
  });

  it("is read through the client from /api/slo", async () => {
    const asked: string[] = [];
    const fetcher: typeof fetch = async (input) => {
      asked.push(String(input));
      return new Response(JSON.stringify({ from: "a", to: "b", window_days: 1, min_sample: 5, indicators: [] }), { status: 200 });
    };
    const client = createClient(fetcher);
    await client.slo(null);
    await client.slo(14);
    expect(asked).toEqual(["/api/slo", "/api/slo?days=14"]);
  });
});

describe("the alerts on the health page", () => {
  it("lists each alert that is true with what was seen and a link to its runbook", async () => {
    render(<HealthPage client={fakeClient()} days={null} />);

    const list = await screen.findByRole("list", { name: "Alerts true now" });
    const [alert] = alerts;
    const item = within(list).getByRole("listitem");
    expect(within(item).getByText(alert!.name)).toBeInTheDocument();
    expect(within(item).getByText(alert!.detail)).toBeInTheDocument();
    expect(within(item).getByRole("link", { name: `Runbook: ${alert!.name}` })).toHaveAttribute(
      "href",
      "https://github.com/erinversfeldcodes/hephaestium/blob/main/docs/runbooks/workers-absent.md",
    );
  });

  it("says that none is true when none is, and does not show an empty list", async () => {
    render(<HealthPage client={fakeClient({ alerts: async () => [] })} days={null} />);

    expect(await screen.findByText("No alert is true now.")).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Alerts true now" })).toBeNull();
  });

  it("is read from the control plane's alerts, as the wire names them", async () => {
    const client = createClient(async () =>
      new Response(JSON.stringify({ alerts: [{ key: "disk", name: "Disk without room", runbook: "docs/runbooks/disk.md", detail: "1 MB free where the floor is 10000 MB" }] })),
    );
    expect(await client.alerts()).toEqual([
      { key: "disk", name: "Disk without room", runbook: "docs/runbooks/disk.md", detail: "1 MB free where the floor is 10000 MB" },
    ]);
  });
});
