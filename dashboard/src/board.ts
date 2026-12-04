import type { Needs, Schedule, TicketSummary } from "./api";
import { ago, unsnake } from "./format";
import { assertNever } from "./never";

export type GroupId = "needs" | "flight" | "shipped";

/** The groups, by what they ask of a person. */
export const groups: readonly { readonly id: GroupId; readonly title: string }[] = [
  { id: "needs", title: "Needs you" },
  { id: "flight", title: "In flight" },
  { id: "shipped", title: "Shipped this week" },
];

const week = 7 * 24 * 3_600_000;

function time(at: string | null | undefined): number {
  const parsed = at === null || at === undefined ? Number.NaN : Date.parse(at);
  return Number.isNaN(parsed) ? 0 : parsed;
}

/** When a ticket last changed: its latest run, its settling, or its approval, whichever is last. 0 when none is known. */
export function changedAt(ticket: TicketSummary): number {
  return Math.max(time(ticket.latest?.at), time(ticket.settledAt), time(ticket.waiting?.since));
}

/**
 * The group a ticket belongs in, or null when it belongs on no part of the board: a ticket
 * that was settled or closed more than a week ago has shipped, but not this week. A merged
 * ticket that is not yet judged stays however old it is, as it still has something to come.
 */
export function groupOf(ticket: TicketSummary, now: Date): GroupId | null {
  if (ticket.needs !== null) return "needs";
  const closed = ticket.settledAt !== null || ticket.pullRequest?.state === "closed";
  if (closed) return now.getTime() - changedAt(ticket) <= week ? "shipped" : null;
  if (ticket.pullRequest?.state === "merged") return "shipped";
  return "flight";
}

/** The tickets of each group that has any, the most recently changed first. */
export function grouped(
  tickets: readonly TicketSummary[],
  now: Date,
): readonly { readonly id: GroupId; readonly title: string; readonly tickets: readonly TicketSummary[] }[] {
  return groups
    .map((group) => ({
      ...group,
      tickets: tickets.filter((t) => groupOf(t, now) === group.id).sort((a, b) => changedAt(b) - changedAt(a)),
    }))
    .filter((group) => group.tickets.length > 0);
}

/** A short account of a ticket's last event: "failed 2 h ago after 3 runs". */
export function lastEvent(ticket: TicketSummary, now: Date): string {
  const when = ago(changedAt(ticket), now.getTime());
  const needs = ticket.needs;
  if (needs !== null) {
    switch (needs.kind) {
      case "failure":
        return `failed ${when} after ${needs.runs} ${needs.runs === 1 ? "run" : "runs"}`;
      case "question":
        return `asked ${when}`;
      case "cancelled":
        return `cancelled ${when}`;
      case "verdict":
        return `judged ${when}`;
      default:
        return assertNever(needs);
    }
  }
  if (ticket.settledAt !== null) return `closed ${when}`;
  if (ticket.pullRequest?.state === "merged") return `merged, last run ${when}`;
  if (ticket.pullRequest?.state === "closed") return `pull request closed, last run ${when}`;
  if (ticket.latest === null || ticket.latest.state === "queued") return `approved ${when}`;
  return `started ${when}`;
}

/** What a ticket asks of a person, in a sentence. A failure says whether it was all of the ticket's runs. */
export function needsText(needs: Needs, runs: number): string {
  switch (needs.kind) {
    case "question":
      return `Asks: \u201c${needs.text}\u201d`;
    case "cancelled":
      return "Cancelled: nothing is queued. Run it again, or close it.";
    case "verdict": {
      const why = needs.holding.length === 0 ? "" : ` It stays open: ${needs.holding.join("; ")}.`;
      return `Judged: ${unsnake(needs.verdict)}. A person decides whether it closes.${why}`;
    }
    case "failure": {
      const times = needs.runs >= runs ? `all ${needs.runs} runs` : `the last ${needs.runs} ${needs.runs === 1 ? "run" : "runs"}`;
      return `Failed: ${needs.step} on ${times}. Fix it, or run it again.`;
    }
    default:
      return assertNever(needs);
  }
}

/** The count against the limit, in words. */
export function openWords(schedule: Schedule): string {
  const needs = schedule.needsYou === 1 ? "needs" : "need";
  return `Open ${schedule.open}/${schedule.limit} (${schedule.inFlight} in flight, ${schedule.needsYou} ${needs} you)`;
}
