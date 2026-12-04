import type { TicketSummary } from "./api";
import { trackOf, type Track } from "./track";

/** Where a ticket stands, in the only words the page uses for it. A run's words are in `runwords.ts`. */
export const ticketStates = ["waiting", "in flight", "needs you", "shipped", "abandoned"] as const;
export type TicketState = (typeof ticketStates)[number];

/** The track of a board row's ticket. */
export function trackOfTicket(ticket: TicketSummary): Track {
  return trackOf({ workloads: ticket.runs, pullRequest: ticket.pullRequest, settled: ticket.settledAt !== null });
}

/**
 * A ticket's state, from its track and what it asks of a person, never from its latest run: a
 * ticket that shipped can have a last run that failed, and one whose reviews are queued is in
 * flight though its latest run is queued. A pull request closed without merging is abandoned
 * whatever else is asked; a ticket that asks something of a person needs them; a merged or closed
 * and judged one is shipped; one waiting for a worker to take its run is waiting.
 */
export function ticketState(ticket: TicketSummary): TicketState {
  if (ticket.pullRequest?.state === "closed") return "abandoned";
  if (ticket.needs !== null) return "needs you";
  if (ticket.settledAt !== null || ticket.pullRequest?.state === "merged") return "shipped";
  return trackOfTicket(ticket).waiting ? "waiting" : "in flight";
}
