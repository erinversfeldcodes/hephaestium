import type { TicketDetail } from "../api";
import { ExternalLink } from "../ExternalLink";

/**
 * The tickets the ticket's runs proposed for gaps outside their change. The runtime filed each,
 * with no label, so none of them is worked until a person approves it. A ticket whose runs proposed
 * nothing has no panel.
 */
export function FollowUpsPanel({ detail }: { readonly detail: TicketDetail }) {
  if (detail.followUps.length === 0) return null;
  return (
    <section className="panel" aria-labelledby="follow-ups-heading">
      <h3 id="follow-ups-heading">Proposed follow-up tickets</h3>
      <ul className="follow-ups" aria-label="Tickets proposed from this ticket">
        {detail.followUps.map((followUp) => (
          <li key={followUp.number}>
            <ExternalLink href={followUp.url}>#{followUp.number}</ExternalLink> {followUp.title}
            {followUp.askedFor.length > 0 && (
              <span className="small">
                {" "}
                (asked for {followUp.askedFor.join(", ")}; filed without it)
              </span>
            )}
          </li>
        ))}
      </ul>
      <p className="small" style={{ margin: 0 }}>
        An agent proposed these and the runtime filed them with no label. Nothing runs one until a person approves it.
      </p>
    </section>
  );
}
