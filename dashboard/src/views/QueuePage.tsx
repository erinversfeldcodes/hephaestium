import { useState } from "react";
import type { Client, Move, QueueEntry } from "../api";
import { ago } from "../board";
import { Link } from "../Link";
import { ticketPath } from "../route";
import { Shown, useRemote } from "../useRemote";

const name = (entry: QueueEntry) => entry.title ?? `#${entry.ticket}`;

/**
 * The runs not yet given, in the order they would be. A move pins: the run is held in the
 * place a person gives it whatever its due time says.
 */
/** When a run is due, as a person reads it. */
function dueIn(at: number, now: Date): string {
  const left = at - now.getTime();
  if (left <= 0) return "due now";
  const minutes = Math.floor(left / 60_000);
  if (minutes < 1) return "due in under a minute";
  if (minutes < 60) return `due in ${minutes} min`;
  return `due in ${Math.floor(minutes / 60)} h`;
}

export function QueuePage({ client }: { readonly client: Client }) {
  // Counted up after each move, so that the list is read again.
  const [read, setRead] = useState(0);
  const [said, setSaid] = useState<string | null>(null);
  const queue = useRemote(() => client.queue(), [client, read]);

  async function move(entry: QueueEntry, to: Move) {
    const answer = await client.move(entry.id, to);
    setSaid(answer.ok ? `Moved ${name(entry)}.` : `${name(entry)} was not moved: ${answer.error}`);
    setRead((n) => n + 1);
  }

  return (
    <section aria-labelledby="queue-heading">
      <h2 id="queue-heading">Queue</h2>
      {said !== null && <p role="status">{said}</p>}
      <Shown state={queue}>
        {(rows) =>
          rows.length === 0 ? (
            <p>Nothing is waiting.</p>
          ) : (
            <ol className="rows">
              {rows.map((entry, i) => (
                <Row key={entry.id} entry={entry} first={i === 0} last={i === rows.length - 1} move={move} />
              ))}
            </ol>
          )
        }
      </Shown>
    </section>
  );
}

function Row({
  entry,
  first,
  last,
  move,
}: {
  readonly entry: QueueEntry;
  readonly first: boolean;
  readonly last: boolean;
  readonly move: (entry: QueueEntry, to: Move) => void;
}) {
  const why = `why-${entry.id}`;
  const control = (label: string, to: Move, cannot: boolean) => (
    <button type="button" disabled={cannot} aria-describedby={cannot ? why : undefined} onClick={() => move(entry, to)}>
      {label}
    </button>
  );

  return (
    <li className="row queued">
      <div className="title">
        <Link to={ticketPath(entry.repository, entry.ticket)}>{name(entry)}</Link>
        <span className="where">{`${entry.repository} #${entry.ticket} \u00b7 ${entry.kind}${entry.lens === null ? "" : ` ${entry.lens}`} \u00b7 queued ${ago(Date.parse(entry.createdAt), new Date())}`}</span>
      </div>
      <div className="small">
        {entry.waitsFor}
        {entry.dueAt !== null && ` \u00b7 ${dueIn(Date.parse(entry.dueAt), new Date())}`}
        {entry.pinned && <b> · pinned</b>}
      </div>
      <div className="moves">
        {control("Move to top", { to: "top" }, first)}
        {control("Move up", { up: 1 }, first)}
        {control("Move down", { down: 1 }, last)}
        {control("Move to bottom", { to: "bottom" }, last)}
        {(first || last) && (
          <span id={why} className="small">
            {first ? "It is already first." : "It is already last."}
          </span>
        )}
      </div>
    </li>
  );
}
