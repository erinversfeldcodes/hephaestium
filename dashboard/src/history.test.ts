import { describe, expect, it } from "vitest";
import type { Gate, LensFinding, PullRequest, ReviewEffort, Run, Trigger } from "./api";
import { noSpend, unknownProvenance } from "./fixtures";
import { historyOf, nextOf, placeWords, triggerWords, type HistoryInput } from "./history";
import { trackOf } from "./track";

const T0 = Date.parse("2026-11-19T09:00:00Z");
const at = (minutes: number) => new Date(T0 + minutes * 60_000).toISOString();
const now = T0 + 120 * 60_000;

function run(id: string, kind: string, state: string, from: number, to: number | null, over: Partial<Run> = {}): Run {
  return { id, kind, state, approvedBy: "octocat", createdAt: at(from), startedAt: at(from), finishedAt: to === null ? null : at(to), trigger: null, pushed: null, branch: null, failedGate: null, worker: null, did: null, spend: noSpend, provenance: unknownProvenance, ...over };
}
const spend = (usd: number): Run["spend"] => ({ ...noSpend, usd, tokens: 1000 });
const pushed = (sha: string) => ({ sha, url: `https://github.com/o/r/commit/${sha}` });
const gate = (name: string, outcome: string): Gate => ({ name, outcome, reason: null, ciCheck: null, durationMs: 10, exitCode: outcome === "failed" ? 1 : 0, output: `${name} output`, omittedLines: 0 });
const pull = (checks: PullRequest["checks"], state: PullRequest["state"] = "open"): PullRequest => ({ number: 326, url: "https://github.com/o/r/pull/326", state, checks });

const finding = (title: string, over: Partial<LensFinding> = {}): LensFinding => ({
  title,
  severity: "high",
  blocking: true,
  state: "resolved",
  location: { path: "test/api_test.exs", line: 612 },
  evidence: null,
  revision: null,
  raisedRound: 1,
  rounds: [1],
  fixedRound: 2,
  commentUrl: "https://github.com/o/r/pull/326#issuecomment-1",
  ...over,
});

const effort: ReviewEffort = {
  localRounds: 0,
  reviews: 6,
  revisions: 2,
  lenses: [
    { lens: "security", reviews: 2, found: 1, resolved: 1, remaining: 0, findings: [finding("Two tests reuse the same workload id")] },
    {
      lens: "spec",
      reviews: 2,
      found: 2,
      resolved: 1,
      remaining: 1,
      findings: [
        finding("The tie-break has no test of its own", { severity: "medium", blocking: false, location: null }),
        finding("Name the helper for what it orders", { severity: "low", blocking: false, state: "remaining", rounds: [1, 2], fixedRound: null }),
      ],
    },
    { lens: "system", reviews: 1, found: 0, resolved: 0, remaining: 0, findings: [] },
  ],
};

// An implementation that failed a gate, a revision for it, a review round of three lenses, a revision for what blocked, and a second round still being read.
const runs: Run[] = [
  run("a", "implementation", "completed", 0, 34, { pushed: pushed("882cbda1"), spend: spend(0.62), failedGate: "format-rust" }),
  run("b", "revision", "completed", 35, 43, { pushed: pushed("e930f1a2"), spend: spend(0.11), trigger: { kind: "gate_failed", gate: "format-rust" } }),
  run("c", "review", "completed", 44, 50, { lens: "security" }),
  run("d", "review", "completed", 44, 50, { lens: "spec" }),
  run("e", "review", "completed", 44, 50, { lens: "system" }),
  run("f", "revision", "completed", 51, 63, { pushed: pushed("6065362f"), spend: spend(0.19), trigger: { kind: "review_blocked", lens: "security, spec", findings: 1 } }),
  run("g", "review", "completed", 64, 70, { lens: "security" }),
  run("h", "review", "completed", 64, 70, { lens: "spec" }),
  run("i", "review", "running", 64, null, { lens: "system" }),
];
const gates = new Map([["a", [gate("format-rust", "failed"), gate("test", "passed")]]]);

function input(over: Partial<HistoryInput> = {}): HistoryInput {
  const pullRequest = over.pullRequest === undefined ? pull("pending") : over.pullRequest;
  const given = over.runs ?? runs;
  return { runs: given, gates, effort, pullRequest, mergedAt: null, now, track: trackOf({ workloads: given, pullRequest, settled: false }), ...over };
}

describe("a ticket's steps in order", () => {
  const history = historyOf(input());

  it("are the runs, the gate that failed, the review rounds, and CI, in the order they happened", () => {
    expect(history.steps.map((s) => s.title)).toEqual([
      "Implemented",
      "Gate failed: format-rust",
      "Revision 1",
      "Review, round 1",
      "Revision 2",
      "Review, round 2",
      "CI: checks running",
    ]);
  });

  it("gives each step's marker: went well, went wrong, or happening now", () => {
    expect(history.steps.map((s) => s.mark)).toEqual(["ok", "bad", "ok", "ok", "ok", "run", "run"]);
  });

  it("says how long a run took, what it cost, and the pull request it opened, and leaves out what is not known", () => {
    expect(history.steps[0]!.facts).toEqual(["34 min", "$0.62", "opened PR #326"]);
    expect(history.steps[2]!.facts).toEqual(["8 min", "$0.11"]);
    // The review rounds name their lenses and what they found; round 2 is still being read.
    expect(history.steps[3]!.facts).toEqual(["security, spec and system", "3 findings"]);
    expect(history.steps[5]!.facts).toEqual(["security, spec and system", "system lens reading now"]);
  });

  it("opens a run to the commit it pushed, and a gate to its output, and says a gate started a revision", () => {
    expect(history.steps[0]!.body).toMatchObject({ kind: "run", commit: { sha: "882cbda1" }, sentence: "The run finished and pushed commit 882cbda." });
    expect(history.steps[1]!.body).toMatchObject({ kind: "gate", gate: { name: "format-rust", output: "format-rust output" }, startsRevision: true });
  });

  it("says what comes next from the track", () => {
    expect(history.next).toBe("Next: CI on the new commit, then merge when it passes and the reviews approve.");
  });

  it("names a step's runs, so that a bar in the Runs panel links to it", () => {
    expect(history.steps[3]!.runIds).toEqual(["c", "d", "e"]);
    expect(history.steps[0]!.key).toBe("step-a");
  });
});

describe("why a revision started", () => {
  it.each<[Trigger | null, string | null]>([
    [{ kind: "gate_failed", gate: "format-rust" }, "because format-rust failed"],
    [{ kind: "review_blocked", lens: "spec", findings: 1 }, "because review found 1 issue that blocks"],
    [{ kind: "review_blocked", lens: "spec", findings: 3 }, "because review found 3 issues that block"],
    [{ kind: "checks_failed", checks: ["rust", "docs"] }, "because rust and docs failed"],
    [{ kind: "base_moved" }, "because main moved"],
    [{ kind: "unknown" }, null],
    [null, null],
  ])("says %j as %j", (trigger, words) => {
    expect(triggerWords(trigger)).toBe(words);
  });

  it("is shown on the revision it belongs to and on no other step", () => {
    const history = historyOf(input());
    const whys = history.steps.map((s) => [s.title, s.why]);
    expect(whys).toEqual([
      ["Implemented", null],
      ["Gate failed: format-rust", null],
      ["Revision 1", "because format-rust failed"],
      ["Review, round 1", null],
      ["Revision 2", "because review found 1 issue that blocks"],
      ["Review, round 2", null],
      ["CI: checks running", null],
    ]);
  });

  // A check is trusted once it is seen to fail on a planted violation.
  const reasonBelongsToItsRevision = (whys: readonly (string | null)[]) => whys[2] === "because format-rust failed" && whys[4] === "because review found 1 issue that blocks";

  it("fails the check when the reason is put on the wrong revision", () => {
    const real = historyOf(input()).steps.map((s) => s.why);
    expect(reasonBelongsToItsRevision(real)).toBe(true);
    const swapped = [...real];
    [swapped[2], swapped[4]] = [swapped[4]!, swapped[2]!];
    expect(reasonBelongsToItsRevision(swapped)).toBe(false);
  });
});

describe("a review round's findings", () => {
  const round = (index: number) => {
    const body = historyOf(input()).steps[index]!.body;
    if (body.kind !== "review") throw new Error("not a review round");
    return body;
  };

  it("show each with its severity, whether it blocks, its lens, its place and its comment", () => {
    expect(round(3).findings?.[0]).toEqual({
      title: "Two tests reuse the same workload id",
      severity: "high",
      blocking: true,
      lens: "security",
      place: "test/api_test.exs:612",
      commentUrl: "https://github.com/o/r/pull/326#issuecomment-1",
      status: { kind: "fixed", revision: 2 },
    });
  });

  it("say a finding a later revision fixed is fixed in that revision, and one still made is open", () => {
    const status = (title: string) => round(3).findings?.find((f) => f.title === title)?.status;
    expect(status("Two tests reuse the same workload id")).toEqual({ kind: "fixed", revision: 2 });
    expect(status("The tie-break has no test of its own")).toEqual({ kind: "fixed", revision: 2 });
    expect(status("Name the helper for what it orders")).toEqual({ kind: "open" });
    // The same finding, made again in round 2, is open there too, and the round names only what it made.
    expect(round(5).findings?.map((f) => [f.title, f.status.kind])).toEqual([["Name the helper for what it orders", "open"]]);
  });

  it("fails the check when a fixed finding is shown open", () => {
    const fixedShownFixed = (statuses: readonly string[]) => statuses[0] === "fixed" && statuses[1] === "fixed" && statuses[2] === "open";
    const real = round(3).findings!.map((f) => f.status.kind);
    expect(fixedShownFixed(real)).toBe(true);
    expect(fixedShownFixed(real.map(() => "open"))).toBe(false);
  });

  it("leaves findings out when the review effort could not be read", () => {
    const body = historyOf(input({ effort: null })).steps[3]!;
    expect(body.body).toMatchObject({ kind: "review", findings: null });
    expect(body.facts).toEqual(["security, spec and system"]);
  });
});

describe("the gate a run failed at comes from the run, not from reading its gates", () => {
  it("is a step of its own though no run's gates were read, and its output is then not known", () => {
    const history = historyOf(input({ gates: new Map() }));
    const step = history.steps.find((s) => s.title === "Gate failed: format-rust");
    expect(step).toBeDefined();
    expect(step!.body).toMatchObject({ kind: "gate", gate: { name: "format-rust", output: null }, startsRevision: true });
  });

  it("is opened to the output of the gate of that name when the gates were read", () => {
    const step = historyOf(input()).steps.find((s) => s.title === "Gate failed: format-rust");
    expect(step!.body).toMatchObject({ gate: { name: "format-rust", output: "format-rust output" } });
  });

  it("is not made from a gate that failed in the reading when the run says it stopped at none", () => {
    const history = historyOf(input({ runs: [{ ...runs[0]!, failedGate: null }, ...runs.slice(1)] }));
    expect(history.steps.map((s) => s.title)).not.toContain("Gate failed: format-rust");
    expect(history.steps[0]!.body).toMatchObject({ sentence: "The run finished and pushed commit 882cbda." });
  });

  it("says in the run's own sentence where it failed", () => {
    const history = historyOf(input({ runs: [run("a", "implementation", "failed", 0, 34, { failedGate: "test" })], gates: new Map(), pullRequest: null }));
    expect(history.steps[0]!.body).toMatchObject({ sentence: "The run failed at the gate test." });
  });
});

describe("what is not known is left out, never guessed", () => {
  it("leaves out a revision's reason when it was kept before it was recorded", () => {
    const history = historyOf(input({ runs: [runs[0]!, { ...runs[1]!, trigger: { kind: "unknown" } }] }));
    expect(history.steps.find((s) => s.title === "Revision 1")?.why).toBeNull();
  });

  it("leaves out how long a run took when it never started, what it cost when it spent nothing, and a commit it did not push", () => {
    const history = historyOf(input({ runs: [run("a", "implementation", "queued", 0, null, { startedAt: null }), ], gates: new Map(), pullRequest: null }));
    expect(history.steps[0]!.facts).toEqual(["queued"]);
    expect(history.steps[0]!.body).toMatchObject({ commit: null, sentence: "The run is waiting for a worker." });
  });

  it("says nothing of a pull request that has none, and of checks that were never reported", () => {
    expect(historyOf(input({ pullRequest: null })).steps.at(-1)!.title).toBe("Review, round 2");
    expect(historyOf(input({ pullRequest: pull("none") })).steps.at(-1)!.title).toBe("Review, round 2");
  });

  it("puts a place without a line as the path alone", () => {
    expect(placeWords({ path: "lib/a.ex", line: null })).toBe("lib/a.ex");
    expect(placeWords(null)).toBeNull();
  });
});

describe("the end of the story", () => {
  const done: Run[] = [
    run("a", "implementation", "completed", 0, 30, { pushed: pushed("882cbda1") }),
    run("j", "completeness", "completed", 300, 303, { verdict: "met" }),
  ];

  it("has the merge and the judging after the runs, and nothing next", () => {
    const history = historyOf(input({ runs: done, pullRequest: pull("passing", "merged"), mergedAt: at(120), gates: new Map(), now: T0 + 290 * 60_000 }));
    expect(history.steps.map((s) => s.title)).toEqual(["Implemented", "CI: checks passing", "Merged", "Judged: met"]);
    expect(history.steps[2]!.facts).toEqual(["PR #326", "2 h ago"]);
  });

  it("says a pull request closed without merging, and not as merged", () => {
    const history = historyOf(input({ runs: [done[0]!], pullRequest: pull("failing", "closed"), gates: new Map() }));
    expect(history.steps.at(-1)).toMatchObject({ title: "Closed without merging", mark: "bad" });
  });

  it("has no next while a run failed, and names the step after the one in progress otherwise", () => {
    expect(nextOf(trackOf({ workloads: [run("a", "implementation", "failed", 0, 5)], pullRequest: null, settled: false }))).toBeNull();
    expect(nextOf(trackOf({ workloads: [run("a", "implementation", "running", 0, null)], pullRequest: null, settled: false }))).toBe("Next: the gates run on the change.");
  });
});
