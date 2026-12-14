import type { TicketDetail } from "../api";
import { when } from "../format";
import { span } from "../timeline";

/**
 * Said above the rest of a ticket's page when the control plane found the ticket waiting with
 * nothing happening: what it waits for, and since when. A ticket that is not stalled has none.
 */
export function StalledPanel({ detail, now }: { readonly detail: TicketDetail; readonly now: number }) {
  const stalled = detail.stalled;
  if (stalled === null) return null;
  const idle = now - Date.parse(stalled.since);
  return (
    <section className="panel" aria-labelledby="stalled-heading">
      <h3 id="stalled-heading">Stalled</h3>
      <p role="status">
        <b>{stalled.text}</b>
      </p>
      <p className="small">
        {Number.isNaN(idle) ? "Nothing has happened since an unknown time." : `Nothing has happened for ${span(Math.max(0, idle))}, since ${when(stalled.since)}.`}{" "}
        This clears when something happens to the ticket.
      </p>
    </section>
  );
}
