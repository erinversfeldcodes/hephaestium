import type { Needs, Schedule, Stalled, TicketSummary } from "./api";
import { ago } from "./format";
import { assertNever } from "./never";
import { ticketState } from "./ticketstate";
import { span } from "./timeline";
import { judgedHeadline } from "./verdict";

export type GroupId = "needs" | "stalled" | "flight" | "shipped" | "abandoned";

/** The groups, by what they ask of a person. */
export const groups: readonly { readonly id: GroupId; readonly title: string }[] = [
  { id: "needs", title: "Needs you" },
  { id: "stalled", title: "Stalled" },
  { id: "flight", title: "In flight" },
  { id: "shipped", title: "Shipped this week" },
  { id: "abandoned", title: "Abandoned this week" },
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
 * The group a ticket belongs in, from its state (see `ticketstate.ts`), or null when it belongs
 * on no part of the board: a ticket that was closed or abandoned more than a week ago is not
 * this week's. A merged ticket that is not yet judged stays however old it is, as it still has
 * something to come.
 */
export function groupOf(ticket: TicketSummary, now: Date): GroupId | null {
  const thisWeek = now.getTime() - changedAt(ticket) <= week;
  const state = ticketState(ticket);
  switch (state) {
    case "needs you":
      return "needs";
    case "stalled":
      return "stalled";
    case "waiting":
    case "in flight":
      return "flight";
    case "shipped":
      return ticket.settledAt === null || thisWeek ? "shipped" : null;
    case "abandoned":
      return thisWeek ? "abandoned" : null;
    default:
      return assertNever(state);
  }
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

/**
 * How long a ticket has been going, counted from when a person approved it, while it is in flight:
 * the time on the step it is on. Null when it is not in flight or the control plane does not hold
 * when it was approved.
 */
export function elapsedWords(ticket: TicketSummary, now: Date): string | null {
  if (ticketState(ticket) !== "in flight" || ticket.approvedAt === null) return null;
  const approved = Date.parse(ticket.approvedAt);
  if (Number.isNaN(approved) || approved > now.getTime()) return null;
  return `${span(now.getTime() - approved)} elapsed`;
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
      case "hand_over":
        return `handed over ${when}`;
      default:
        return assertNever(needs);
    }
  }
  if (ticket.settledAt !== null) return `closed ${when}`;
  if (ticket.pullRequest?.state === "merged") {
    return ticket.mergedAt === null ? `merged, last run ${when}` : `merged ${ago(Date.parse(ticket.mergedAt), now.getTime())}`;
  }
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
      return `${judgedHeadline(needs.verdict)}. A person decides whether it closes.${why}`;
    }
    case "hand_over": {
      const names = needs.checks.join(", ");
      const was = needs.checks.length === 1 ? "was" : "were";
      if (needs.answer === null) {
        return `Handed over: ${names} ${was} not revised. Confirm the explanation, or say it is wrong.`;
      }
      const who = needs.answer.by ?? "A person";
      return needs.answer.answer === "confirm"
        ? `Handed over: ${names} ${was} not revised. ${who} confirmed the explanation; the pull request is yours to act on.`
        : `Handed over: ${names} ${was} not revised. ${who} said the explanation is wrong.`;
    }
    case "failure": {
      const times =
        needs.runs >= runs
          ? needs.runs === 1
            ? "its only run"
            : `all ${needs.runs} runs`
          : needs.runs === 1
            ? "the last run"
            : `the last ${needs.runs} runs`;
      return `Failed: ${needs.step} on ${times}. Fix it, or run it again.`;
    }
    default:
      return assertNever(needs);
  }
}

/** What a stalled ticket is waiting for and for how long nothing has happened, in a sentence. */
export function stalledText(stalled: Stalled, now: Date): string {
  const idle = now.getTime() - Date.parse(stalled.since);
  return Number.isNaN(idle) ? `Stalled: ${stalled.text}` : `Stalled for ${span(Math.max(0, idle))}: ${stalled.text}`;
}

/** The count against the limit, in words. */
export function openWords(schedule: Schedule): string {
  const needs = schedule.needsYou === 1 ? "needs" : "need";
  return `Open ${schedule.open}/${schedule.limit} (${schedule.inFlight} in flight, ${schedule.needsYou} ${needs} you)`;
}
