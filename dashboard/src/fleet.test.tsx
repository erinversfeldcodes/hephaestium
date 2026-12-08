import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createClient } from "./api";
import { errorWords } from "./fleet";
import { span } from "./format";
import { fakeClient, fleet, fleetThin } from "./fixtures";
import { NavigateContext } from "./Link";
import { parseRoute } from "./route";
import { FleetPage } from "./views/FleetPage";

describe("the words of a prediction", () => {
  it("says a length of time in the unit a person reads it in", () => {
    expect([span(45), span(90), span(7200)]).toEqual(["45 s", "1.5 min", "2.0 hours"]);
  });

  it("signs the error, and says why there is none where there is none", () => {
    expect(errorWords({ predicted: 8.2, actual: 8, error: 0.025 })).toBe("+2.5%");
    expect(errorWords({ predicted: 6, actual: 8, error: -0.25 })).toBe("-25.0%");
    expect(errorWords({ predicted: 90, actual: 0, error: null })).toBe("nothing happened to compare with");
    expect(errorWords({ predicted: null, actual: 0.7, error: null })).toBe("not predicted");
    expect(errorWords(null)).toBe("not predicted");
  });
});

describe("the fleet page", () => {
  it("shows what is predicted for the slots, with the figures it comes from", async () => {
    render(<FleetPage client={fakeClient()} slots={null} />);

    expect(await screen.findByText(/for 2 slots and at most 3 open tickets/)).toBeInTheDocument();
    expect(screen.getByText("8.6 a day", { selector: "dd" })).toBeInTheDocument();
    expect(screen.getByText("$12.90 a day")).toBeInTheDocument();
    expect(screen.getByText("1.6 min")).toBeInTheDocument();
    expect(screen.getByText(/runs took 10.0% longer for each other run beside them/)).toBeInTheDocument();
  });

  it("says where it binds now and next, each with the figure behind it, and when the budget binds first", async () => {
    render(<FleetPage client={fakeClient()} slots={null} />);

    await screen.findByText(/Now: demand\. Next, once that is relaxed: open-ticket limit\./);
    expect(screen.getByText(/The budget binds before the slots do\./)).toBeInTheDocument();
    const slots = screen.getByText("slots", { selector: "strong" }).closest("li")!;
    expect(slots).toHaveTextContent("2 slots at 3850 seconds a run");
    expect(slots).toHaveTextContent("at most 46.2 a day");
  });

  it("sets what was predicted at an earlier time beside what happened, with the error, and says of a moment too thin that it was not predicted", async () => {
    render(<FleetPage client={fakeClient()} slots={null} />);

    await screen.findByText(/Mean error over 2 figures: 2.5%/);
    const table = screen.getAllByRole("table")[0]!;
    const runs = within(table).getByRole("row", { name: /Runs a day/ });
    expect(runs).toHaveTextContent("8.2");
    expect(runs).toHaveTextContent("8.0");
    expect(runs).toHaveTextContent("+2.5%");
    expect(within(table).getByRole("row", { name: /Wait for a slot/ })).toHaveTextContent("nothing happened to compare with");
    expect(screen.getByText(/Not predicted: 9 runs ended in the 14 days read/)).toBeInTheDocument();
  });

  it("predicts nothing where too few runs were recorded, and says how few", async () => {
    render(<FleetPage client={fakeClient({ fleet: async () => fleetThin })} slots={null} />);

    expect(await screen.findByRole("status")).toHaveTextContent("Nothing is predicted: 7 runs ended in the 14 days read, and at least 20 are needed");
    expect(screen.getByText(/7 of the 20 runs needed/)).toBeInTheDocument();
    expect(screen.queryByText("Where it binds")).toBeNull();
    expect(screen.queryByText("Predicted")).toBeNull();
    expect(screen.getByText(/No error could be measured/)).toBeInTheDocument();
  });

  it("asks for the slots it is told, and goes to the address for the number typed", async () => {
    const asked = vi.fn(async () => fleet);
    const navigate = vi.fn();
    render(
      <NavigateContext.Provider value={navigate}>
        <FleetPage client={fakeClient({ fleet: asked })} slots={4} />
      </NavigateContext.Provider>,
    );
    await screen.findByLabelText("Slots to predict for");
    expect(asked).toHaveBeenCalledWith(4);

    const input = screen.getByLabelText("Slots to predict for");
    await userEvent.clear(input);
    await userEvent.type(input, "6{Enter}");
    expect(navigate).toHaveBeenCalledWith("/fleet?slots=6");
  });

  it("does not go anywhere for a number the control plane would refuse, and says what it takes", async () => {
    const navigate = vi.fn();
    render(
      <NavigateContext.Provider value={navigate}>
        <FleetPage client={fakeClient()} slots={null} />
      </NavigateContext.Provider>,
    );
    const input = await screen.findByLabelText("Slots to predict for");
    await userEvent.clear(input);
    await userEvent.type(input, "99");

    expect(screen.getByRole("button", { name: "Predict" })).toBeDisabled();
    expect(screen.getByText(/A whole number from 1 to 64/)).toBeInTheDocument();
    expect(navigate).not.toHaveBeenCalled();
  });

  it("is the page at /fleet, for the slots that are asked for within what the control plane allows", () => {
    expect(parseRoute("/fleet", "")).toEqual({ page: "fleet", slots: null });
    expect(parseRoute("/fleet", "?slots=3")).toEqual({ page: "fleet", slots: 3 });
    for (const bad of ["?slots=0", "?slots=65", "?slots=x"]) expect(parseRoute("/fleet", bad)).toEqual({ page: "fleet", slots: null });
  });

  it("is read through the client from /api/fleet", async () => {
    const asked: string[] = [];
    const fetcher: typeof fetch = async (input) => {
      asked.push(String(input));
      return new Response("{}", { status: 200 });
    };
    await createClient(fetcher).fleet(null).catch(() => undefined);
    await createClient(fetcher).fleet(3).catch(() => undefined);
    expect(asked).toEqual(["/api/fleet", "/api/fleet?slots=3"]);
  });
});
