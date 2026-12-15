import { describe, expect, it } from "vitest";
import type { Requirement, RequirementChange, Verdict, VerdictTrigger } from "./api";
import { currentTag, deltaWords, earlierTag, evidenceWords, judgedHeadline, metWords, sinceThen, statusWords, triggerWords } from "./verdict";

const requirement = (text: string, status: string, over: Partial<Requirement> = {}): Requirement => ({
  status,
  text,
  evidenceKind: "test",
  evidence: "a_test",
  gap: null,
  settledBy: "evidence",
  writtenStatus: null,
  ...over,
});
const verdict = (requirements: Requirement[], over: Partial<Verdict> = {}): Verdict => ({
  workload: "w",
  at: "2026-11-22T10:00:00Z",
  verdict: "owed",
  trigger: { kind: "scheduled" },
  owed: [],
  couldNotCheck: [],
  writtenVerdict: null,
  changes: null,
  requirements,
  ...over,
});

// Nov 22: requirements 2 and 3 not met. Now: 3 is met, 2 still not.
const earlier = verdict([requirement("one", "met"), requirement("two", "not_met"), requirement("three", "not_met"), requirement("four", "met")]);
const latest = verdict([requirement("one", "met"), requirement("two", "not_met"), requirement("three", "met"), requirement("four", "met")]);

describe("the verdict in words", () => {
  it("counts the requirements that are met", () => {
    expect(metWords(latest)).toBe("3 of 4 requirements met");
    expect(metWords(verdict([requirement("one", "met")]))).toBe("1 of 1 requirement met");
  });

  it("counts an owed requirement as open, and says so", () => {
    expect(metWords(verdict([requirement("a", "owed"), requirement("c", "met")]))).toBe("1 of 2 requirements met");
  });

  it("says a requirement that could not be checked is not checked, never not met: '1 met, 3 not checked'", () => {
    const checked = verdict([
      requirement("a", "met"),
      requirement("b", "cannot_judge", { evidenceKind: null, evidence: null }),
      requirement("c", "cannot_judge", { evidenceKind: null, evidence: null }),
      requirement("d", "cannot_judge", { evidenceKind: null, evidence: null }),
    ]);
    expect(metWords(checked)).toBe("1 met, 3 not checked");
    expect(metWords(checked)).not.toContain("not met");
    expect(metWords(verdict([requirement("a", "met"), requirement("b", "not_met"), requirement("c", "cannot_judge"), requirement("d", "owed")]))).toBe(
      "1 met, 1 not met, 1 owed, 1 not checked",
    );
  });

  it("headlines a verdict that could not be judged as that, and any other as judged", () => {
    expect(judgedHeadline("cannot_judge")).toBe("Could not be judged");
    expect(judgedHeadline("not_met")).toBe("Judged: not met");
    expect(statusWords(requirement("b", "cannot_judge"))).toBe("not checked");
  });

  it.each<[VerdictTrigger, string | null]>([
    [{ kind: "merged", pullRequest: "58" }, "after PR #58 merged"],
    [{ kind: "merged", pullRequest: null }, "after its pull request merged"],
    [{ kind: "scheduled" }, "judged again on schedule"],
    [{ kind: "reapproved" }, "after a re-approval"],
    [{ kind: "rolled_up" }, "rolled up from the tickets under it"],
    [{ kind: "landed_elsewhere", pullRequest: null }, "after another change landed what its pull request would have"],
    [{ kind: "unknown" }, null],
  ])("says what prompted it: %j", (trigger, words) => {
    expect(triggerWords(trigger)).toBe(words);
  });

  it("says the evidence as kind and place, and says when there is none", () => {
    expect(evidenceWords(requirement("a", "met", { evidenceKind: "test", evidence: "parses_guard_on_function" }))).toBe("test · parses_guard_on_function");
    expect(evidenceWords(requirement("a", "met", { evidenceKind: "observed", evidence: null }))).toBe("observed");
    expect(evidenceWords(requirement("a", "not_met", { evidenceKind: null, evidence: null }))).toBe("no evidence found");
  });
});

describe("what changed since an earlier verdict", () => {
  it("compares each requirement by its text with the latest, whichever the verdicts in between", () => {
    expect(sinceThen(earlier, latest)).toEqual([
      { text: "one", change: "unchanged_met" },
      { text: "two", change: "unchanged_unmet" },
      { text: "three", change: "newly_met" },
      { text: "four", change: "unchanged_met" },
    ]);
  });

  it("finds a requirement that went from met to not met, one that is new, and one that is gone", () => {
    const before = verdict([requirement("kept", "met"), requirement("gone", "met")]);
    const now = verdict([requirement("kept", "not_met"), requirement("added", "met")]);
    expect(sinceThen(before, now)).toEqual([
      { text: "kept", change: "newly_unmet" },
      { text: "gone", change: "removed" },
      { text: "added", change: "new" },
    ]);
  });

  it("says it in a line by the number each requirement has in the latest", () => {
    expect(deltaWords(earlier, latest)).toBe("Since then: requirement 3 went from not met to met. Requirement 2 is still not met.");
    const same = verdict([requirement("one", "met"), requirement("two", "met")]);
    expect(deltaWords(same, same)).toBe("Since then: nothing has changed.");
    expect(deltaWords(latest, latest)).toBe("Since then: requirement 2 is still not met.");
  });

  it("tags a requirement of the latest verdict for what changed since the one before, and one of an earlier verdict for what became of it", () => {
    const tags: [RequirementChange | undefined, string | null, string | null][] = [
      ["newly_met", "newly met", "met in the latest"],
      ["newly_unmet", "newly not met", "not met in the latest"],
      ["unchanged_met", null, null],
      ["unchanged_unmet", null, "still not met"],
      ["new", "new", null],
      ["removed", null, "gone from the latest"],
      [undefined, null, null],
    ];
    for (const [change, current, past] of tags) {
      expect([currentTag(change), earlierTag(change)]).toEqual([current, past]);
    }
  });
});
