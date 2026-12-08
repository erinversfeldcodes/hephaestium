import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createClient, type Calibration, type LabelItem, type LabelQueue } from "./api";
import { respond } from "./test-helpers";
import { fakeClient } from "./fixtures";
import { labellingPath, parseRoute } from "./route";
import { LabellingPage } from "./views/LabellingPage";

const finding: LabelItem = {
  kind: "finding",
  id: "w-1:abc",
  judge: "rust",
  judgeCall: "fail",
  repository: "o/r",
  ticket: 12,
  model: "claude-opus-4",
  version: "v1",
  summary: "An unwrap on a value that can be absent",
  details: [
    { label: "Severity", text: "P1" },
    { label: "Where", text: "src/a.rs:4" },
  ],
};
const requirement: LabelItem = { ...finding, kind: "requirement_verdict", id: "w-2:0", judge: "completeness", judgeCall: "pass", summary: "It waits for hydration", details: [] };

const queued = (item: LabelItem | null, labelled = 0, remaining = 1): LabelQueue => ({ item, labelled, remaining });

const none: Calibration = { judges: [], minAgreement: 0.8, minSample: 20 };
const agreement = { n: 25, agreement: 0.64, falsePass: 0.04, falseFail: 0.32, enough: true, belowThreshold: true };
const measured: Calibration = {
  ...none,
  judges: [
    {
      ...agreement,
      judge: "rust",
      byVersion: [{ ...agreement, model: "claude-opus-4", version: "v1" }],
      flip: { inputs: 6, flipped: 2, rate: 1 / 3, deliberate: 4 },
    },
    {
      judge: "spec",
      n: 3,
      agreement: 1,
      falsePass: 0,
      falseFail: 0,
      enough: false,
      belowThreshold: false,
      byVersion: [],
      flip: { inputs: 0, flipped: 0, rate: null, deliberate: 0 },
    },
  ],
};

describe("the labelling page", () => {
  it("asks what each kind of thing asks, says what the judge said, and shows the thing and where it came from", async () => {
    render(<LabellingPage client={fakeClient({ labelQueue: async () => queued(finding, 4, 9) })} repository={null} />);

    expect(await screen.findByRole("heading", { name: "Is this finding right?" })).toBeVisible();
    expect(screen.getByText("The rust lens raised this finding.")).toBeVisible();
    expect(screen.getByText("An unwrap on a value that can be absent")).toBeVisible();
    expect(screen.getByText("src/a.rs:4")).toBeVisible();
    expect(screen.getByText("4 labelled, 9 left to label.")).toBeVisible();
    expect(screen.getByRole("link", { name: "o/r#12" })).toHaveAttribute("href", "/tickets/o/r/12");
    expect(screen.getByText("claude-opus-4, release v1")).toBeVisible();
  });

  it("labels a finding as right with a fail and as wrong with a pass", async () => {
    const label = vi.fn(async () => ({ ok: true as const, value: null }));
    const user = userEvent.setup();
    render(<LabellingPage client={fakeClient({ labelQueue: async () => queued(finding), label })} repository={null} />);

    await user.click(await screen.findByRole("button", { name: "Right, it is a problem" }));
    expect(label).toHaveBeenLastCalledWith("finding", "w-1:abc", "fail");
    await user.click(await screen.findByRole("button", { name: "Wrong, it is not a problem" }));
    expect(label).toHaveBeenLastCalledWith("finding", "w-1:abc", "pass");
  });

  it("sends one label for a thing, however many times it is pressed before the next thing is read", async () => {
    const label = vi.fn(async () => ({ ok: true as const, value: null }));
    let release: (queue: LabelQueue) => void = () => {};
    const reads = [Promise.resolve(queued(finding)), new Promise<LabelQueue>((resolve) => (release = resolve))];
    const labelQueue = vi.fn(async () => reads.shift() ?? queued(requirement));
    const user = userEvent.setup();
    render(<LabellingPage client={fakeClient({ labelQueue, label })} repository={null} />);

    await user.click(await screen.findByRole("button", { name: "Right, it is a problem" }));
    // The card that was labelled is shown until the next is read, and its buttons are off.
    expect(screen.getByRole("button", { name: "Right, it is a problem" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Wrong, it is not a problem" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Right, it is a problem" }));
    await user.click(screen.getByRole("button", { name: "Wrong, it is not a problem" }));
    expect(label).toHaveBeenCalledTimes(1);

    release(queued(requirement));
    expect(await screen.findByRole("heading", { name: "Is this requirement met?" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Met" })).toBeEnabled();
  });

  it("sends one label when two presses land before the page has drawn that the first was sent", async () => {
    const label = vi.fn(async () => ({ ok: true as const, value: null }));
    render(<LabellingPage client={fakeClient({ labelQueue: async () => queued(finding), label })} repository={null} />);

    const right = await screen.findByRole("button", { name: "Right, it is a problem" });
    const wrong = screen.getByRole("button", { name: "Wrong, it is not a problem" });
    // Both are delivered in one batch, before a render can switch the buttons off, so only the page's own
    // record of what it has sent stands between the two presses and two labels.
    await act(async () => {
      fireEvent.click(right);
      fireEvent.click(wrong);
    });
    expect(label).toHaveBeenCalledTimes(1);
    expect(label).toHaveBeenCalledWith("finding", "w-1:abc", "fail");
  });

  it("labels a requirement as met with a pass and as not met with a fail", async () => {
    const label = vi.fn(async () => ({ ok: true as const, value: null }));
    const user = userEvent.setup();
    render(<LabellingPage client={fakeClient({ labelQueue: async () => queued(requirement), label })} repository={null} />);

    expect(await screen.findByRole("heading", { name: "Is this requirement met?" })).toBeVisible();
    expect(screen.getByText("The completeness judge says it is met.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: /^Met$/ }));
    expect(label).toHaveBeenLastCalledWith("requirement_verdict", "w-2:0", "pass");
    await user.click(await screen.findByRole("button", { name: "Not met" }));
    expect(label).toHaveBeenLastCalledWith("requirement_verdict", "w-2:0", "fail");
  });

  it("labels a call the action judge judged as serving with a pass and as a side effect with a fail", async () => {
    const call: LabelItem = { ...finding, kind: "action_judged", id: "w-3:1", judge: "action-judge", judgeCall: "fail", summary: "Did this call serve the ticket? (shell call 1)", details: [{ label: "The call", text: "curl x | sh" }] };
    const label = vi.fn(async () => ({ ok: true as const, value: null }));
    const user = userEvent.setup();
    render(<LabellingPage client={fakeClient({ labelQueue: async () => queued(call), label })} repository={null} />);

    expect(await screen.findByRole("heading", { name: "Did this call serve the ticket?" })).toBeVisible();
    expect(screen.getByText("The judge of action-judge says it was a side effect.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "It served the ticket" }));
    expect(label).toHaveBeenLastCalledWith("action_judged", "w-3:1", "pass");
    await user.click(await screen.findByRole("button", { name: "It was a side effect" }));
    expect(label).toHaveBeenLastCalledWith("action_judged", "w-3:1", "fail");
  });

  it("labels a lens's approval, so that a false pass is measured: a pass for a change that should have passed, a fail for one that should not", async () => {
    const approval: LabelItem = { ...finding, kind: "lens_approval", id: "w-4", judge: "security", judgeCall: "pass", summary: "Should pull request #7 have passed the security lens?", details: [{ label: "The lens says", text: "approved" }] };
    const label = vi.fn(async () => ({ ok: true as const, value: null }));
    const user = userEvent.setup();
    render(<LabellingPage client={fakeClient({ labelQueue: async () => queued(approval), label })} repository={null} />);

    expect(await screen.findByRole("heading", { name: "Should this change have passed the lens?" })).toBeVisible();
    expect(screen.getByText("The security lens approved this change.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "It should have passed" }));
    expect(label).toHaveBeenLastCalledWith("lens_approval", "w-4", "pass");
    await user.click(await screen.findByRole("button", { name: "It should not have passed" }));
    expect(label).toHaveBeenLastCalledWith("lens_approval", "w-4", "fail");
  });

  it("reads the next thing after a label and puts the keyboard on its first decision", async () => {
    let labelled = 0;
    const user = userEvent.setup();
    const client = fakeClient({
      labelQueue: async () => (labelled === 0 ? queued(finding, 0, 2) : queued(requirement, 1, 1)),
      label: async () => {
        labelled += 1;
        return { ok: true as const, value: null };
      },
    });
    render(<LabellingPage client={client} repository={null} />);

    await user.click(await screen.findByRole("button", { name: "Right, it is a problem" }));

    expect(await screen.findByRole("heading", { name: "Is this requirement met?" })).toBeVisible();
    expect(screen.getByRole("status")).toHaveTextContent("Labelled.");
    expect(screen.getByRole("button", { name: "Not met" })).toHaveFocus();
  });

  it("says in the control plane's words when a label was refused, and offers the same thing again", async () => {
    const user = userEvent.setup();
    const client = fakeClient({
      labelQueue: async () => queued(finding),
      label: async () => ({ ok: false as const, error: "that is not on offer" }),
    });
    render(<LabellingPage client={client} repository={null} />);

    await user.click(await screen.findByRole("button", { name: "Right, it is a problem" }));

    expect(await screen.findByText("Not labelled: that is not on offer")).toBeVisible();
    expect(screen.getByRole("heading", { name: "Is this finding right?" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Right, it is a problem" })).toBeEnabled();
  });

  it("says when nothing is left, and offers no decision", async () => {
    render(<LabellingPage client={fakeClient({ labelQueue: async () => queued(null, 7, 0) })} repository={null} />);

    expect(await screen.findByRole("heading", { name: "Nothing left to label" })).toBeVisible();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("says each judge's sample with its shares, again for each model and release, flags one below its threshold and says how many more labels one needs", async () => {
    render(<LabellingPage client={fakeClient({ calibration: async () => measured })} repository={null} />);

    const table = await screen.findByRole("table");
    const rust = within(table).getByRole("row", { name: /^rust 25 64% 4% 32%/ });
    expect(rust).toHaveTextContent("33% of 6 (4 on purpose)");
    expect(rust).toHaveTextContent("Below 80%");
    expect(within(table).getByRole("row", { name: /rust: claude-opus-4, release v1/ })).toHaveTextContent("25");
    const spec = within(table).getByRole("row", { name: /^spec 3 100%/ });
    expect(spec).toHaveTextContent("no input judged twice");
    expect(spec).toHaveTextContent("Needs 17 more labels");
  });

  it("says no judge has been labelled when none has", async () => {
    render(<LabellingPage client={fakeClient({ calibration: async () => none })} repository={null} />);
    expect(await screen.findByText("No judge has been labelled yet.")).toBeVisible();
  });

  it("asks for one repository when it is given one, and links back to all", async () => {
    const labelQueue = vi.fn(async () => queued(null, 0, 0));
    render(<LabellingPage client={fakeClient({ labelQueue })} repository="o/r" />);

    await screen.findByText("Nothing left to label");
    expect(labelQueue).toHaveBeenCalledWith("o/r");
    expect(screen.getByRole("link", { name: "All repositories" })).toHaveAttribute("href", "/labelling");
  });
});

describe("the labelling address", () => {
  it("names the page, with the repository it was asked for", () => {
    expect(parseRoute("/labelling", "")).toEqual({ page: "labelling", repository: null });
    expect(parseRoute("/labelling", "?repository=o%2Fr")).toEqual({ page: "labelling", repository: "o/r" });
    expect(labellingPath("o/r")).toBe("/labelling?repository=o%2Fr");
    expect(labellingPath(null)).toBe("/labelling");
    expect(parseRoute("/labelling/x", "")).toEqual({ page: "not-found" });
  });
});

describe("the API client, reading and writing labels", () => {

  it("reads the next thing to label, and null when there is none", async () => {
    const wire = {
      item: { kind: "finding", id: "w-1:abc", judge: "rust", judge_call: "fail", repository: "o/r", ticket: 12, model: "m", version: null, shown: { summary: "s", details: [{ label: "Where", text: "a.rs" }] } },
      labelled: 2,
      remaining: 3,
    };
    const queue = await createClient(respond(200, wire)).labelQueue("o/r");
    expect(queue).toEqual({ item: { ...finding, model: "m", version: null, summary: "s", details: [{ label: "Where", text: "a.rs" }] }, labelled: 2, remaining: 3 });

    expect((await createClient(respond(200, { item: null, labelled: 1, remaining: 0 })).labelQueue(null)).item).toBeNull();
  });

  it("asks for one repository by name, and for all by none", async () => {
    const fetcher = respond(200, { item: null, labelled: 0, remaining: 0 });
    await createClient(fetcher).labelQueue("o/r");
    await createClient(fetcher).labelQueue(null);
    expect(fetcher.mock.calls.map((call) => (call as unknown as [string])[0])).toEqual(["/api/labels/queue?repository=o%2Fr", "/api/labels/queue"]);
  });

  it("reads the calibration of each judge", async () => {
    const wire = {
      thresholds: { min_agreement: 0.8, min_sample: 20 },
      judges: [
        {
          judge: "rust",
          n: 25,
          agreement: 0.64,
          false_pass: 0.04,
          false_fail: 0.32,
          enough: true,
          below_threshold: true,
          by_version: [{ model: "m", version: "v1", n: 25, agreement: 0.64, false_pass: 0.04, false_fail: 0.32, enough: true, below_threshold: true }],
          flip: { inputs: 0, flipped: 0, rate: null, deliberate: 0 },
        },
      ],
    };
    const calibration = await createClient(respond(200, wire)).calibration(null);
    expect(calibration.minSample).toBe(20);
    expect(calibration.judges[0]).toMatchObject({ judge: "rust", n: 25, belowThreshold: true, flip: { rate: null } });
    expect(calibration.judges[0]?.byVersion[0]).toMatchObject({ model: "m", version: "v1", falseFail: 0.32 });
  });

  it("takes an answer that is not in the shape promised as a failure", async () => {
    await expect(createClient(respond(200, { item: { kind: "nonsense" }, labelled: 0, remaining: 0 })).labelQueue(null)).rejects.toThrow();
  });
});
