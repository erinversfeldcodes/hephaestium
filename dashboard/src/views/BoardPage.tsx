import { useState } from "react";
import type { Client, TicketSummary } from "../api";
import { usd } from "../format";
import { elapsedWords, grouped, lastEvent, needsText, openWords, stalledText, type GroupId } from "../board";
import {
  byStep,
  defaults,
  pressed,
  readPreferences,
  sortTickets,
  writePreferences,
  type Preferences,
  type Section,
  type SortKey,
} from "../boardview";
import { Link } from "../Link";
import { PullRequestLink } from "../PullRequestLink";
import { ticketPath } from "../route";
import { ticketState, trackOfTicket } from "../ticketstate";
import { Shown, useRemote } from "../useRemote";

/**
 * The tickets as rows grouped by what they ask of a person: those that need one, those in
 * flight, those that shipped this week and those abandoned this week. Each row says what it
 * needs, so a person need not open it, and draws where the ticket is on a six-step track. A
 * section with nothing in it is not shown. A section rolls up from its heading; its columns sort
 * both ways, and its rows can be grouped by the step each ticket is on. What a person chose is
 * kept in the browser, and a browser that refuses to keep it still shows the board.
 */
export function BoardPage({ client }: { readonly client: Client }) {
  const tickets = useRemote(() => client.tickets(), [client]);
  const schedule = useRemote(() => client.schedule(), [client]);
  const [preferences, setPreferences] = useState<Preferences>(() => readPreferences());

  function change(id: GroupId, section: Partial<Section>) {
    setPreferences((now) => {
      const next = { ...now, [id]: { ...(now[id] ?? defaults[id]), ...section } };
      writePreferences(next);
      return next;
    });
  }

  return (
    <section aria-labelledby="board-heading">
      <h2 id="board-heading">Board</h2>
      {schedule.kind === "loaded" && <p className="small">{openWords(schedule.value)}</p>}
      <Shown state={tickets}>
        {(rows) => {
          if (rows.length === 0) return <p>No ticket is waiting or has had a run yet.</p>;
          const now = new Date();
          const shown = grouped(rows, now);
          if (shown.length === 0) return <p>Nothing needs you, is in flight, shipped or abandoned this week.</p>;
          return (
            <>
              <p className="small">
                What needs you, what is moving, what shipped this week and what was abandoned, across {new Set(rows.map((t) => t.repository)).size}{" "}
                {new Set(rows.map((t) => t.repository)).size === 1 ? "repository" : "repositories"}.
              </p>
              {shown.map((group) => (
                <Group
                  key={group.id}
                  id={group.id}
                  title={group.title}
                  tickets={group.tickets}
                  section={preferences[group.id] ?? defaults[group.id]}
                  change={(section) => change(group.id, section)}
                  now={now}
                />
              ))}
            </>
          );
        }}
      </Shown>
    </section>
  );
}

const columns: readonly { readonly key: SortKey; readonly label: string; readonly className: string }[] = [
  { key: "ticket", label: "Ticket", className: "c-ticket" },
  { key: "changed", label: "Last change", className: "c-changed" },
  { key: "step", label: "Step", className: "c-step" },
  { key: "pr", label: "Pull request", className: "c-pr" },
  { key: "spend", label: "Spend", className: "c-spend" },
];

/** How a column sorted one way says so, to a reader of the table and to the eye. */
const directions = {
  asc: { aria: "ascending", arrow: " ↑" },
  desc: { aria: "descending", arrow: " ↓" },
} as const;

function Group({
  id,
  title,
  tickets,
  section,
  change,
  now,
}: {
  readonly id: GroupId;
  readonly title: string;
  readonly tickets: readonly TicketSummary[];
  readonly section: Section;
  readonly change: (section: Partial<Section>) => void;
  readonly now: Date;
}) {
  const { folded, sort, grouped: byStepOn } = section;
  return (
    <section aria-labelledby={`group-${id}`} className="group">
      <div className="group-head">
        <h3 id={`group-${id}`}>
          <button type="button" className="fold" aria-expanded={!folded} aria-controls={`rows-${id}`} onClick={() => change({ folded: !folded })}>
            <span aria-hidden="true">{folded ? "▸" : "▾"}</span> {title}
          </button>
        </h3>
        <span className="count">{tickets.length}</span>
      </div>
      <div id={`rows-${id}`} role="table" aria-label={title} hidden={folded}>
        <div role="row" className="rowhead">
          {columns.map((column) => {
            const sorted = sort.by === column.key ? directions[sort.dir] : null;
            return (
              <div key={column.key} role="columnheader" className={column.className} aria-sort={sorted?.aria ?? "none"}>
                <button type="button" onClick={() => change({ sort: pressed(sort, column.key) })}>
                  {column.label}
                  <span aria-hidden="true">{sorted?.arrow ?? ""}</span>
                </button>
                {column.key === "step" && (
                  <button type="button" className="group-toggle" aria-pressed={byStepOn} onClick={() => change({ grouped: !byStepOn })}>
                    Group by step
                  </button>
                )}
              </div>
            );
          })}
        </div>
        {byStepOn ? (
          byStep(tickets, sort).map((step) => (
            <div key={step.step} role="rowgroup" className="step-group">
              <div role="row" className="step-head">
                <div role="rowheader">
                  {step.name} <span className="count">{step.tickets.length}</span>
                </div>
              </div>
              <div className="rows">
                {step.tickets.map((ticket) => (
                  <Row key={`${ticket.repository}#${ticket.number}`} ticket={ticket} now={now} />
                ))}
              </div>
            </div>
          ))
        ) : (
          <div role="rowgroup" className="rows">
            {sortTickets(tickets, sort).map((ticket) => (
              <Row key={`${ticket.repository}#${ticket.number}`} ticket={ticket} now={now} />
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

function Row({ ticket, now }: { readonly ticket: TicketSummary; readonly now: Date }) {
  const track = trackOfTicket(ticket);
  const state = ticketState(ticket);
  const runs = ticket.runs.filter((r) => r.kind !== "review").length;
  const elapsed = elapsedWords(ticket, now);
  return (
    <div role="row" className="row" data-needs={ticket.needs?.kind}>
      <div role="cell" className="title">
        <Link to={ticketPath(ticket.repository, ticket.number)}>{ticket.title ?? `#${ticket.number}`}</Link>
        <span className="where">
          <span className="state" data-state={state}>
            {state}
          </span>
          {` ${ticket.repository} #${ticket.number} · ${lastEvent(ticket, now)}`}
        </span>
        {ticket.needs !== null && <span className="ask">{needsText(ticket.needs, runs)}</span>}
        {ticket.stalled !== null && <span className="ask">{stalledText(ticket.stalled, now)}</span>}
        {ticket.held !== null && <span className="small">{ticket.held}</span>}
      </div>
      <div role="cell">
        <ol className="track" aria-label="Steps">
          {track.steps.map((step) => (
            <li
              key={step.id}
              tabIndex={0}
              aria-label={step.say}
              aria-current={step.state === "now" || step.state === "bad" ? "step" : undefined}
              data-step={step.id}
              data-state={step.state}
              data-say={step.say}
            />
          ))}
        </ol>
        <div className="stage">
          <b>{track.stage}</b>
          {track.detail !== null && ` · ${track.detail}`}
          {elapsed !== null && <span className="elapsed">{` · ${elapsed}`}</span>}
        </div>
      </div>
      <div role="cell" className="links">
        {ticket.pullRequest === null ? <span className="small">no PR yet</span> : <PullRequestLink pullRequest={ticket.pullRequest} />}
      </div>
      <div role="cell" className="num">
        {usd(ticket.spendUsd)}
        <small>{ticket.workloads === 0 ? "no run yet" : `${ticket.workloads} ${ticket.workloads === 1 ? "run" : "runs"}`}</small>
      </div>
    </div>
  );
}
