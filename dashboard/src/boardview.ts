import type { TicketSummary } from "./api";
import { changedAt, groups, type GroupId } from "./board";
import { trackOfTicket } from "./ticketstate";
import type { StepId } from "./track";

/** What a section's rows are ordered by. */
export type SortKey = "changed" | "ticket" | "step" | "pr" | "spend";
export type Direction = "asc" | "desc";
export interface Sort {
  readonly by: SortKey;
  readonly dir: Direction;
}

/** The order the board has until a person chooses another: most recently changed first. */
export const defaultSort: Sort = { by: "changed", dir: "desc" };

/** The way a column sorts the first time it is pressed: what is most wanted first. */
const first: Readonly<Record<SortKey, Direction>> = { changed: "desc", ticket: "asc", step: "asc", pr: "asc", spend: "desc" };

/** Pressing the column a section is sorted by reverses it; pressing another sorts by that one. */
export function pressed(current: Sort, key: SortKey): Sort {
  return current.by === key ? { by: key, dir: current.dir === "asc" ? "desc" : "asc" } : { by: key, dir: first[key] };
}

export const stepOrder: readonly StepId[] = ["run", "gates", "review", "ci", "merged", "judged"];
export const stepNames: Readonly<Record<StepId, string>> = { run: "Run", gates: "Gates", review: "Review", ci: "CI", merged: "Merged", judged: "Judged" };

/** The step a ticket is on: the first that is going on or has failed, or the last when all are done. */
export function stepOf(ticket: TicketSummary): StepId {
  const track = trackOfTicket(ticket);
  return track.steps.find((step) => step.state === "now" || step.state === "bad")?.id ?? "judged";
}

const compareKey = (a: TicketSummary, b: TicketSummary, by: SortKey): number => {
  switch (by) {
    case "changed":
      return changedAt(a) - changedAt(b);
    case "ticket":
      return a.repository.localeCompare(b.repository) || a.number - b.number;
    case "step":
      return stepOrder.indexOf(stepOf(a)) - stepOrder.indexOf(stepOf(b));
    case "pr":
      return (a.pullRequest?.number ?? 0) - (b.pullRequest?.number ?? 0);
    case "spend":
      return a.spendUsd - b.spendUsd || a.workloads - b.workloads;
  }
};

/** The tickets in the order asked for. Ties keep the most recently changed first, and a ticket with no pull request comes after those that have one either way. */
export function sortTickets(tickets: readonly TicketSummary[], sort: Sort): readonly TicketSummary[] {
  const sign = sort.dir === "asc" ? 1 : -1;
  return [...tickets].sort((a, b) => {
    if (sort.by === "pr" && (a.pullRequest === null) !== (b.pullRequest === null)) return a.pullRequest === null ? 1 : -1;
    return sign * compareKey(a, b, sort.by) || changedAt(b) - changedAt(a) || a.repository.localeCompare(b.repository) || a.number - b.number;
  });
}

/** A section's tickets under the step each is on, in step order, with the steps that have none left out. */
export function byStep(tickets: readonly TicketSummary[], sort: Sort): readonly { readonly step: StepId; readonly name: string; readonly tickets: readonly TicketSummary[] }[] {
  const sorted = sortTickets(tickets, sort);
  return stepOrder
    .map((step) => ({ step, name: stepNames[step], tickets: sorted.filter((ticket) => stepOf(ticket) === step) }))
    .filter((group) => group.tickets.length > 0);
}

/** What a person keeps of one section of the board in the browser. */
export interface Section {
  readonly folded: boolean;
  readonly sort: Sort;
  readonly grouped: boolean;
}
export type Preferences = Readonly<Record<GroupId, Section>>;

const initial: Section = { folded: false, sort: defaultSort, grouped: false };
export const defaults: Preferences = Object.fromEntries(groups.map((group) => [group.id, initial])) as Preferences;

export const STORAGE_KEY = "hephaestium.board";

const sortKeys: readonly SortKey[] = ["changed", "ticket", "step", "pr", "spend"];

function section(value: unknown): Section {
  if (typeof value !== "object" || value === null) return initial;
  const raw = value as Record<string, unknown>;
  const sort = typeof raw["sort"] === "object" && raw["sort"] !== null ? (raw["sort"] as Record<string, unknown>) : {};
  const by = sortKeys.find((key) => key === sort["by"]);
  const dir = sort["dir"] === "asc" || sort["dir"] === "desc" ? sort["dir"] : undefined;
  return {
    folded: raw["folded"] === true,
    sort: by !== undefined && dir !== undefined ? { by, dir } : defaultSort,
    grouped: raw["grouped"] === true,
  };
}

/** What was kept, read as far as it is sound: anything that is not what was written reads as the default for that part. */
export function parsePreferences(text: string | null): Preferences {
  if (text === null) return defaults;
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return defaults;
  }
  if (typeof value !== "object" || value === null) return defaults;
  const raw = value as Record<string, unknown>;
  return Object.fromEntries(groups.map((group) => [group.id, section(raw[group.id])])) as Preferences;
}

/** The preferences kept in this browser. A browser that refuses its storage keeps none, and the board shows as it is by default. */
export function readPreferences(storage: () => Storage = () => window.localStorage): Preferences {
  try {
    return parsePreferences(storage().getItem(STORAGE_KEY));
  } catch {
    return defaults;
  }
}

/** Keeps the preferences, if the browser lets it; the board is the same either way. */
export function writePreferences(preferences: Preferences, storage: () => Storage = () => window.localStorage): void {
  try {
    storage().setItem(STORAGE_KEY, JSON.stringify(preferences));
  } catch {
    // Storage is refused, full or absent: what was chosen holds for this visit only.
  }
}
