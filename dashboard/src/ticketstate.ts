import type { Needs, PullRequest, Stalled, TicketSummary } from "./api";
import { trackOf, type Track } from "./track";

/** Where a ticket stands, in the only words the page uses for it. A run's words are in `runwords.ts`. */
export const ticketStates = ["waiting", "in flight", "stalled", "needs you", "shipped", "abandoned"] as const;
export type TicketState = (typeof ticketStates)[number];

/** The track of a board row's ticket. */
export function trackOfTicket(ticket: TicketSummary): Track {
  return trackOf({ workloads: ticket.runs, pullRequest: ticket.pullRequest, settled: ticket.settledAt !== null });
}

/** What a ticket's state is read from, whether the ticket is a row of the board or the page of one. */
export interface StateInput {
  readonly pullRequest: PullRequest | null;
  readonly needs: Needs | null;
  /** True once the ticket has been judged and closed. */
  readonly settled: boolean;
  /** True while the ticket's next step is a worker taking its run. */
  readonly waiting: boolean;
  /** What the control plane found when the ticket was waiting and nothing had happened for the stalled time, or null. */
  readonly stalled: Stalled | null;
}

/**
 * A ticket's state, from its track and what it asks of a person, never from its latest run: a
 * ticket that shipped can have a last run that failed, and one whose reviews are queued is in
 * flight though its latest run is queued. A pull request closed without merging is abandoned
 * whatever else is asked; a ticket that asks something of a person needs them; a merged or closed
 * and judged one is shipped; one waiting for a worker to take its run is waiting. A ticket the
 * control plane found waiting with nothing happening is stalled, which is not the same as
 * waiting or in flight: it asks nothing of a person, and nothing is going to move it.
 */
export function stateOf({ pullRequest, needs, settled, waiting, stalled }: StateInput): TicketState {
  if (pullRequest?.state === "closed") return "abandoned";
  if (needs !== null) return "needs you";
  if (stalled !== null) return "stalled";
  if (settled || pullRequest?.state === "merged") return "shipped";
  return waiting ? "waiting" : "in flight";
}

/** The state of a board row's ticket. */
export function ticketState(ticket: TicketSummary): TicketState {
  return stateOf({
    pullRequest: ticket.pullRequest,
    needs: ticket.needs,
    settled: ticket.settledAt !== null,
    waiting: trackOfTicket(ticket).waiting,
    stalled: ticket.stalled,
  });
}
