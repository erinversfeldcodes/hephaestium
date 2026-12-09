import type { TicketDetail } from "../api";

/**
 * The paths a ticket may change, as the ticket named them when its work was made, and what holds the
 * ticket back when something does. A change to any file no pattern matches is refused before the push,
 * and a ticket whose paths could be the same files as those of a running ticket waits for it. A ticket
 * that names no paths is not limited and has no panel, unless something holds it back.
 */
export function PathsPanel({ detail }: { readonly detail: TicketDetail }) {
  if (detail.paths.length === 0 && detail.held === null) return null;
  return (
    <section className="panel" aria-labelledby="paths-heading">
      <h3 id="paths-heading">Paths it may change</h3>
      {detail.paths.length > 0 ? (
        <>
          <ul className="paths" aria-label="Paths this ticket may change">
            {detail.paths.map((path) => (
              <li key={path}>
                <code>{path}</code>
              </li>
            ))}
          </ul>
          <p className="small" style={{ margin: 0 }}>
            Read from the ticket when its work was made. A change to any other file, a deleted or renamed one included, is refused before the push and
            asks you to widen the list or ask for a smaller change.
          </p>
        </>
      ) : (
        <p className="small" style={{ margin: 0 }}>
          The ticket names no paths, so its change is not limited.
        </p>
      )}
      {detail.held !== null && (
        <p className="held" role="status">
          <b>Held back:</b> {detail.held}
        </p>
      )}
    </section>
  );
}
