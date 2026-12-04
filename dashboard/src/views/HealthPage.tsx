import type { Client, SloIndicator, SloReport } from "../api";
import { Link } from "../Link";
import { ticketPath } from "../route";
import { budgetWords, meterValue, statusWords, valueWords, windowWords } from "../slo";
import { Shown, useRemote } from "../useRemote";

/**
 * The service levels: each indicator over a stated window, with its objective, the budget that
 * is left, and how many events stand behind it. A budget that is burnt says what to look at.
 * An indicator that cannot be said says why, and shows no figure.
 */
export function HealthPage({ client, days }: { readonly client: Client; readonly days: number | null }) {
  const report = useRemote(() => client.slo(days), [client, days]);

  return (
    <section aria-labelledby="health-heading">
      <h2 id="health-heading">Health</h2>
      <Shown state={report}>{(value) => <Report report={value} />}</Shown>
    </section>
  );
}

function Report({ report }: { readonly report: SloReport }) {
  const window = windowWords(report.windowDays, report.to);
  return (
    <>
      <p className="sub">{`Over ${window}. An indicator with fewer than ${report.minSample} events behind it says it is unknown and shows no figure.`}</p>
      {report.indicators.map((indicator) => (
        <Indicator key={indicator.key} indicator={indicator} window={window} />
      ))}
    </>
  );
}

function Indicator({ indicator, window }: { readonly indicator: SloIndicator; readonly window: string }) {
  const id = `health-${indicator.key}`;
  return (
    <article className="indicator" data-status={indicator.status} aria-labelledby={id}>
      <h3 id={id}>{indicator.name}</h3>
      <p className="verdict" data-status={indicator.status}>
        {statusWords(indicator.status)}
        {indicator.unknown !== null && `: ${indicator.unknown}`}
      </p>
      <dl>
        <dt>Measured</dt>
        <dd>{valueWords(indicator)}</dd>
        <dt>Objective</dt>
        <dd>{indicator.objective}</dd>
        <dt>Budget</dt>
        <dd>
          {indicator.budget !== null && <meter min={0} max={1} value={meterValue(indicator.budget)} aria-label={`${indicator.name}: share of the budget left`} />}{" "}
          {budgetWords(indicator.budget)}
        </dd>
        <dt>Window</dt>
        <dd>{window}</dd>
        <dt>Sample</dt>
        <dd>{`${indicator.sample} ${indicator.sampleUnit}`}</dd>
      </dl>
      {indicator.lookAt.length > 0 && (
        <>
          <h4>What to look at</h4>
          <ul>
            {indicator.lookAt.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </>
      )}
      {indicator.tickets.length > 0 && (
        <ul aria-label={`Tickets behind ${indicator.name}`}>
          {indicator.tickets.map((ticket) => (
            <li key={`${ticket.repository}#${ticket.number}`}>
              <Link to={ticketPath(ticket.repository, ticket.number)}>{`${ticket.repository}#${ticket.number}`}</Link>
              {`: ${ticket.why}`}
            </li>
          ))}
        </ul>
      )}
      <details>
        <summary>{`What ${indicator.name.toLowerCase()} measures, and what it cannot know`}</summary>
        <p>{indicator.measures}</p>
        <p>{indicator.cannotKnow}</p>
      </details>
    </article>
  );
}
