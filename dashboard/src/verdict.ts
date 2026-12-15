import type { Requirement, RequirementChange, Verdict, VerdictTrigger } from "./api";
import { unsnake } from "./format";

/** A requirement is met only when the verdict says so; owed, not met and cannot-judge are all still open. */
export const isMet = (requirement: Requirement): boolean => requirement.status === "met";

/** A requirement the judge could not check: not met is the one thing it must never be called. */
export const isNotChecked = (requirement: Requirement): boolean => requirement.status === "cannot_judge";

/** How many of a verdict's requirements are met, not met, not checked and owed, and how many it has. */
export function counts(verdict: Verdict): {
  readonly met: number;
  readonly notMet: number;
  readonly notChecked: number;
  readonly owed: number;
  readonly total: number;
} {
  const some = (status: string) => verdict.requirements.filter((r) => r.status === status).length;
  return { met: some("met"), notMet: some("not_met"), notChecked: some("cannot_judge"), owed: some("owed"), total: verdict.requirements.length };
}

/**
 * How many of a verdict's requirements are met, in words: "3 of 4 requirements met". Where any
 * was not checked it says so and does not count it as unmet: "1 met, 3 not checked".
 */
export function metWords(verdict: Verdict): string {
  const { met, notMet, notChecked, owed, total } = counts(verdict);
  if (notChecked === 0) return `${met} of ${total} ${total === 1 ? "requirement" : "requirements"} met`;
  return [`${met} met`, notMet > 0 ? `${notMet} not met` : null, owed > 0 ? `${owed} owed` : null, `${notChecked} not checked`]
    .filter((part) => part !== null)
    .join(", ");
}

/** What a verdict's word is, as a headline: "Judged: not met", and "Could not be judged" where it could not be. */
export function judgedHeadline(verdict: string): string {
  return verdict === "cannot_judge" ? "Could not be judged" : `Judged: ${unsnake(verdict)}`;
}

/** What was out of reach, in a line, for a verdict that lists anything. */
export function outOfReachWords(verdict: Verdict): string | null {
  return verdict.couldNotCheck.length === 0 ? null : `Out of reach: ${verdict.couldNotCheck.join("; ")}`;
}

/** What prompted a verdict, in words, or null when the control plane did not record it. */
export function triggerWords(trigger: VerdictTrigger): string | null {
  switch (trigger.kind) {
    case "merged":
      return trigger.pullRequest === null ? "after its pull request merged" : `after PR #${trigger.pullRequest} merged`;
    case "scheduled":
      return "judged again on schedule";
    case "reapproved":
      return "after a re-approval";
    case "rolled_up":
      return "rolled up from the tickets under it";
    case "landed_elsewhere":
      return "after another change landed what its pull request would have";
    case "unknown":
      return null;
  }
}

/** The evidence of a requirement, as "test · parses_guard_on_function"; a requirement with none says so. */
export function evidenceWords(requirement: Requirement): string {
  if (requirement.evidenceKind === null && requirement.evidence === null) return "no evidence found";
  return [requirement.evidenceKind, requirement.evidence].filter((part) => part !== null).join(" · ");
}

/** A status the control plane writes in snake case, as words: "not_met" is "not met", and "cannot_judge" is "not checked". */
export const statusWords = (requirement: Requirement): string =>
  isNotChecked(requirement) ? "not checked" : unsnake(requirement.status);

/** The small tag a requirement of the verdict now current carries for what changed since the one before. */
export function currentTag(change: RequirementChange | undefined): string | null {
  switch (change) {
    case "newly_met":
      return "newly met";
    case "newly_unmet":
      return "newly not met";
    case "new":
      return "new";
    default:
      return null;
  }
}

/** What changed in each requirement of an earlier verdict by the time of the latest: matched by their text, as the control plane does. */
export function sinceThen(earlier: Verdict, latest: Verdict): readonly { readonly text: string; readonly change: RequirementChange }[] {
  const was = new Map(earlier.requirements.flatMap((r) => (r.text === null ? [] : [[r.text, isMet(r)] as const])));
  const is = new Map(latest.requirements.flatMap((r) => (r.text === null ? [] : [[r.text, isMet(r)] as const])));
  const kept = [...was].map(([text, met]): { text: string; change: RequirementChange } => {
    const now = is.get(text);
    if (now === undefined) return { text, change: "removed" };
    return { text, change: met ? (now ? "unchanged_met" : "newly_unmet") : now ? "newly_met" : "unchanged_unmet" };
  });
  const added = [...is.keys()].filter((text) => !was.has(text)).map((text): { text: string; change: RequirementChange } => ({ text, change: "new" }));
  return [...kept, ...added];
}

/** The small tag on a requirement of an earlier verdict, for what became of it in the latest. */
export function earlierTag(change: RequirementChange | undefined): string | null {
  switch (change) {
    case "newly_met":
      return "met in the latest";
    case "newly_unmet":
      return "not met in the latest";
    case "unchanged_unmet":
      return "still not met";
    case "removed":
      return "gone from the latest";
    default:
      return null;
  }
}

/**
 * A line saying what changed since an earlier verdict, by the number each requirement has in the
 * latest: "requirement 3 went from not met to met; requirement 2 is still not met". A requirement
 * that is the same and met is not mentioned.
 */
export function deltaWords(earlier: Verdict, latest: Verdict): string {
  const number = (text: string) => latest.requirements.findIndex((r) => r.text === text) + 1;
  // What changed is told before what stayed as it was.
  const stayed = (change: RequirementChange) => (change === "unchanged_unmet" ? 1 : 0);
  const parts = [...sinceThen(earlier, latest)].sort((a, b) => stayed(a.change) - stayed(b.change)).flatMap(({ text, change }) => {
    switch (change) {
      case "newly_met":
        return [`requirement ${number(text)} went from not met to met`];
      case "newly_unmet":
        return [`requirement ${number(text)} went from met to not met`];
      case "unchanged_unmet":
        return [`requirement ${number(text)} is still not met`];
      case "new":
        return [`requirement ${number(text)} is new`];
      case "removed":
        return [`"${text}" is no longer a requirement`];
      case "unchanged_met":
        return [];
    }
  });
  const [first, ...rest] = parts;
  if (first === undefined) return "Since then: nothing has changed.";
  return `Since then: ${first}.${rest.map((part) => ` ${part.charAt(0).toUpperCase()}${part.slice(1)}.`).join("")}`;
}
