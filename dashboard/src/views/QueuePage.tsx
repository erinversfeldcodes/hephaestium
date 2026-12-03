import { useEffect, useRef, useState } from "react";
import type { Client, Move, QueueEntry } from "../api";
import { ago } from "../format";
import { Link } from "../Link";
import { ticketPath } from "../route";
import { Shown, useReloadable } from "../useRemote";

const name = (entry: QueueEntry) => entry.title ?? `#${entry.ticket}`;

/** When a run is due, as a person reads it. */
function dueIn(at: number, now: number): string {
  const left = at - now;
  if (left <= 0) return "due now";
  const minutes = Math.floor(left / 60_000);
  if (minutes < 1) return "due in under a minute";
  if (minutes < 60) return `due in ${minutes} min`;
  return `due in ${Math.floor(minutes / 60)} h`;
}

/**
 * The runs not yet given, in the order they would be. A move pins: the run is held in the
 * place a person gives it whatever its due time says.
 */
export function QueuePage({ client }: { readonly client: Client }) {
  const [said, setSaid] = useState<string | null>(null);
  const [queue, reload] = useReloadable(() => client.queue(), [client]);
  const list = useRef<HTMLOListElement>(null);
  // The control a person used last. A move can leave it with nothing to do (a run moved to the top
  // cannot move up), and a disabled control drops focus to the page, so focus is handed to a control
  // of the same row once the list has been read again.
  const used = useRef<{ readonly id: string; readonly label: string } | null>(null);

  useEffect(() => {
    const was = used.current;
    if (was === null || queue.kind !== "loaded") return;
    used.current = null;
    const active = document.activeElement;
    const row = [...(list.current?.children ?? [])].find((li) => (li as HTMLElement).dataset["run"] === was.id);
    // A person who has moved on to something else keeps their place.
    if (active !== null && active !== document.body && !row?.contains(active)) return;
    const controls = [...(row?.querySelectorAll<HTMLButtonElement>(".moves button") ?? [])];
    (controls.find((b) => b.dataset["move"] === was.label && !b.disabled) ?? controls.find((b) => !b.disabled))?.focus();
  }, [queue]);

  async function move(entry: QueueEntry, to: Move, label: string): Promise<void> {
    used.current = { id: entry.id, label };
    const answer = await client.move(entry.id, to);
    setSaid(answer.ok ? `Moved ${name(entry)}.` : `${name(entry)} was not moved: ${answer.error}`);
    reload();
  }

  return (
    <section aria-labelledby="queue-heading">
      <h2 id="queue-heading">Queue</h2>
      <p role="status">{said}</p>
      <Shown state={queue}>
        {(rows) => {
          const now = Date.now();
          return rows.length === 0 ? (
            <p>Nothing is waiting.</p>
          ) : (
            <ol className="rows" ref={list}>
              {rows.map((entry, i) => (
                <Row key={entry.id} entry={entry} now={now} first={i === 0} last={i === rows.length - 1} move={move} />
              ))}
            </ol>
          );
        }}
      </Shown>
    </section>
  );
}

function Row({
  entry,
  now,
  first,
  last,
  move,
}: {
  readonly entry: QueueEntry;
  readonly now: number;
  readonly first: boolean;
  readonly last: boolean;
  readonly move: (entry: QueueEntry, to: Move, label: string) => Promise<void>;
}) {
  const why = `why-${entry.id}`;
  const control = (label: string, to: Move, cannot: boolean) => (
    <button
      type="button"
      data-move={label}
      disabled={cannot}
      aria-describedby={cannot ? why : undefined}
      onClick={() => void move(entry, to, label)}
    >
      {label}
    </button>
  );

  return (
    <li className="row queued" data-run={entry.id}>
      <div className="title">
        <Link to={ticketPath(entry.repository, entry.ticket)}>{name(entry)}</Link>
        <span className="where">{`${entry.repository} #${entry.ticket} \u00b7 ${entry.kind}${entry.lens === null ? "" : ` ${entry.lens}`} \u00b7 queued ${ago(Date.parse(entry.createdAt), now)}`}</span>
      </div>
      <div className="small">
        {entry.waitsFor}
        {entry.dueAt !== null && ` \u00b7 ${dueIn(Date.parse(entry.dueAt), now)}`}
        {entry.pinned && <b> · pinned</b>}
      </div>
      <div className="moves">
        {control("Move to top", { kind: "top" }, first)}
        {control("Move up", { kind: "up", by: 1 }, first)}
        {control("Move down", { kind: "down", by: 1 }, last)}
        {control("Move to bottom", { kind: "bottom" }, last)}
        {(first || last) && (
          <span id={why} className="small">
            {first && last ? "It is the only one waiting." : first ? "It is already first." : "It is already last."}
          </span>
        )}
      </div>
    </li>
  );
}
