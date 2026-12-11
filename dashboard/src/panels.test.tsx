import { render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ApiError, createClient } from "./api";
import { fakeClient } from "./fixtures";
import type { Follow } from "./stream";
import { RunPage } from "./views/RunPage";

const quiet: Follow = () => new Promise(() => undefined);

describe("a run's gates", () => {
  it("lists each gate with its result and, for a deferred one, the check it was left to", async () => {
    render(<RunPage client={fakeClient()} id="w-2" follow={quiet} />);

    const table = await screen.findByRole("table", { name: "Gates" });
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows[0]).toHaveTextContent("formatpassed");
    expect(rows[1]).toHaveTextContent(
      "testdeferredtimed out after 60s (left to the check ci / test)",
    );
  });

  it("says when the run kept none, and when they cannot be read", async () => {
    const { unmount } = render(
      <RunPage
        client={fakeClient({ gates: async () => [] })}
        id="w-2"
        follow={quiet}
      />,
    );
    expect(
      await screen.findByText("This run has kept no gates."),
    ).toBeInTheDocument();
    unmount();

    render(
      <RunPage
        client={fakeClient({
          gates: async () => Promise.reject(new ApiError(500, "x")),
        })}
        id="w-2"
        follow={quiet}
      />,
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "could not be read",
    );
  });
});

describe("the client's reads of the three panels", () => {
  const respond = (body: unknown): typeof fetch =>
    vi.fn(async () => new Response(JSON.stringify(body)));

  it("reads each from its own route and refuses a body of another shape", async () => {
    const fetcher = respond({
      gates: [{ name: "format", outcome: "passed", duration_ms: 3, exit_code: 0, output: "all formatted", omitted_lines: 4 }],
    });
    expect(await createClient(fetcher).gates("w 1")).toEqual([
      {
        name: "format",
        outcome: "passed",
        reason: null,
        ciCheck: null,
        durationMs: 3,
        exitCode: 0,
        output: "all formatted",
        omittedLines: 4,
      },
    ]);
    // A gate with no output kept has none, and no lines are said to be left out.
    expect(await createClient(respond({ gates: [{ name: "test", outcome: "deferred" }] })).gates("w")).toEqual([
      { name: "test", outcome: "deferred", reason: null, ciCheck: null, durationMs: null, exitCode: null, output: null, omittedLines: 0 },
    ]);
    expect(fetcher).toHaveBeenCalledWith(
      "/api/workloads/w%201/gates",
      expect.anything(),
    );

    await expect(
      createClient(respond({ gates: [{ outcome: "passed" }] })).gates("w"),
    ).rejects.toBeInstanceOf(ApiError);
    await expect(
      createClient(respond({})).verdicts("o/r", 1),
    ).rejects.toBeInstanceOf(ApiError);
    await expect(
      createClient(
        respond({
          local_rounds: 0,
          reviews: 0,
          revisions: 0,
          lenses: [{ lens: "x" }],
        }),
      ).reviewEffort("o/r", 1),
    ).rejects.toBeInstanceOf(ApiError);
  });

  it("reads a verdict whose requirements carry evidence, where the contract puts it and where it was kept before", async () => {
    const verdict = (evidence: Record<string, unknown>) => ({
      workload: "w",
      at: null,
      trigger: { kind: "unknown" },
      owed: [],
      changes: null,
      verdict: {
        verdict: "met",
        requirements: [{ status: "met", gap: "", settled_by: "evidence", evidence }],
      },
    });
    const [where] = await createClient(respond({ verdicts: [verdict({ kind: "test", where: "a_test" })] })).verdicts("o/r", 1);
    expect(where?.requirements[0]).toEqual({
      status: "met",
      text: null,
      evidenceKind: "test",
      evidence: "a_test",
      gap: null,
      settledBy: "evidence",
      writtenStatus: null,
    });
    const [detail] = await createClient(respond({ verdicts: [verdict({ kind: "test", detail: "d" })] })).verdicts("o/r", 1);
    expect(detail?.requirements[0]).toMatchObject({ evidenceKind: "test", evidence: "d" });
  });
});
