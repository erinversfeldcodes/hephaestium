import type { Alert, Client, SloIndicator, SloReport } from "../api";
import { Link } from "../Link";
import { healthPath, ticketPath } from "../route";
import { budgetWords, meterValue, runbookUrl, statusWords, valueWords, windowWords } from "../slo";
import { Shown, useRemote } from "../useRemote";

/**
 * The service levels: each indicator over a stated window, with its objective, the budget that
 * is left, and how many events stand behind it. A budget that is burnt says what to look at.
 * An indicator that cannot be said says why, and shows no figure.
 */
/** The windows a person can ask for: each is read by the control plane, which refuses more than 90 days. */
const WINDOWS = [7, 14, 28, 90] as const;

export function HealthPage({ client, days }: { readonly client: Client; readonly days: number | null }) {
  const report = useRemote(() => client.slo(days), [client, days]);
  const alerts = useRemote(() => client.alerts(), [client]);

  return (
    <section aria-labelledby="health-heading">
      <h2 id="health-heading">Health</h2>
      <nav aria-label="Window">
        <span>Window </span>
        {WINDOWS.map((each) => (
          <span key={each}>
            <Link to={healthPath(each)} current={each === (report.kind === "loaded" ? report.value.windowDays : days)}>{`${each} days`}</Link>{" "}
          </span>
        ))}
      </nav>
      <Shown state={alerts}>{(value) => <Alerts alerts={value} />}</Shown>
      <Shown state={report}>{(value) => <Report report={value} />}</Shown>
    </section>
  );
}

/** What is wrong now, each with the runbook that says what to do. Nothing is shown to look at when nothing is. */
function Alerts({ alerts }: { readonly alerts: readonly Alert[] }) {
  if (alerts.length === 0) return <p className="sub">No alert is true now.</p>;
  return (
    <ul className="alerts" aria-label="Alerts true now">
      {alerts.map((alert) => (
        <li key={alert.key} data-alert={alert.key}>
          <strong>{alert.name}</strong>
          <p>{alert.detail}</p>
          <a href={runbookUrl(alert.runbook)} aria-label={`Runbook: ${alert.name}`}>
            Runbook
          </a>
        </li>
      ))}
    </ul>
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
