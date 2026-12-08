import { useContext, useState, type FormEvent } from "react";
import type { Client, FleetCut, FleetError, FleetReport } from "../api";
import { errorWords, runs } from "../fleet";
import { percent, span, usd } from "../format";
import { NavigateContext } from "../Link";
import { fleetPath } from "../route";
import { TableScroll } from "../TableScroll";
import { Shown, useRemote } from "../useRemote";

/**
 * What a number of slots would do, predicted from the records: runs and tickets a day, cost, and
 * the wait for a slot; where the prediction is checked against what happened, and what binds next.
 * Where the records are too few it says how few and predicts nothing.
 */
export function FleetPage({ client, slots }: { readonly client: Client; readonly slots: number | null }) {
  const report = useRemote(() => client.fleet(slots), [client, slots]);

  return (
    <section aria-labelledby="fleet-heading">
      <h2 id="fleet-heading">Fleet</h2>
      <Shown state={report}>{(value) => <Report report={value} />}</Shown>
    </section>
  );
}

function Report({ report }: { readonly report: FleetReport }) {
  return (
    <>
      <Ask report={report} />
      <p className="sub">{`Predicted from the last ${report.windowDays} days of records, for ${report.slots} ${report.slots === 1 ? "slot" : "slots"} and at most ${report.limit} open tickets.`}</p>
      {report.refused !== null ? <Refused report={report} /> : <Predicted report={report} />}
      <Backtest report={report} />
    </>
  );
}

/** The number of slots to predict for, asked for by the keyboard as well as the pointer. */
function Ask({ report }: { readonly report: FleetReport }) {
  const navigate = useContext(NavigateContext);
  const [asked, setAsked] = useState(String(report.slots));
  const valid = /^[0-9]+$/.test(asked) && Number(asked) >= 1 && Number(asked) <= 64;

  function go(event: FormEvent) {
    event.preventDefault();
    if (valid) navigate(fleetPath(Number(asked)));
  }

  return (
    <form onSubmit={go} className="slots-ask">
      <label>
        Slots to predict for
        <input type="text" inputMode="numeric" pattern="[0-9]*" value={asked} onChange={(event) => setAsked(event.target.value)} aria-describedby="ask-why" />
      </label>{" "}
      <button type="submit" disabled={!valid}>
        Predict
      </button>
      <span id="ask-why">{valid ? "" : " A whole number from 1 to 64."}</span>
    </form>
  );
}

function Refused({ report }: { readonly report: FleetReport }) {
  const refused = report.refused!;
  return (
    <>
      <p role="status" className="refused">{`Nothing is predicted: ${refused.reason}.`}</p>
      <p>{`${refused.sample} of the ${refused.needed} runs needed. A prediction from fewer would be a guess, so there is none. The back-test below says the same of each earlier moment it tried.`}</p>
    </>
  );
}

function Predicted({ report }: { readonly report: FleetReport }) {
  const p = report.prediction!;
  const c = report.constraints!;
  const m = report.model!;
  return (
    <>
      <h3>Predicted</h3>
      <dl className="figures">
        <dt>Runs finished</dt>
        <dd>{runs(p.runsPerDay)}</dd>
        <dt>Tickets delivered</dt>
        <dd>{p.ticketsPerDay === null ? `not known: ${m.deliveredTickets} merged in the window, at least 3 needed` : runs(p.ticketsPerDay)}</dd>
        <dt>Cost</dt>
        <dd>{p.costPerDay === null ? "not known: no run reported dollars" : `${usd(p.costPerDay)} a day`}</dd>
        <dt>Cost for each ticket</dt>
        <dd>{p.costPerTicket === null ? "not known" : usd(p.costPerTicket)}</dd>
        <dt>Wait for a slot</dt>
        <dd>{p.stable ? (p.meanWaitSeconds === null ? "not known" : span(p.meanWaitSeconds)) : `no steady wait: runs arrive faster than the slots finish them, and the queue grows by ${p.backlogGrowthPerDay.toFixed(1)} runs a day`}</dd>
        <dt>Slots busy</dt>
        <dd>{`${p.busySlots.toFixed(1)} of ${p.slots} (${percent(p.utilisation, 1)})`}</dd>
      </dl>
      {p.extrapolated && <p role="note">{`More slots than the records show runs sharing the machine (up to ${m.runs} runs read), so the cost of sharing is carried past what was seen.`}</p>}

      <h3>Where it binds</h3>
      <p>{c.binds === null ? "Nothing can be said." : `Now: ${c.binds}.${c.next === null ? "" : ` Next, once that is relaxed: ${c.next}.`}${c.budgetBinds ? " The budget binds before the slots do." : ""}`}</p>
      <ul className="constraints">
        {c.all.map((constraint) => (
          <li key={constraint.name} data-binds={constraint.name === c.binds}>
            <strong>{constraint.name}</strong>
            {constraint.ceiling !== null && `: at most ${runs(constraint.ceiling)}`}
            {`. ${constraint.figure}`}
          </li>
        ))}
      </ul>

      <h3>What it was read from</h3>
      <dl className="figures">
        <dt>Runs</dt>
        <dd>{`${m.runs} ended in ${report.observed.days.toFixed(0)} days, ${m.arrivalsPerDay.toFixed(1)} queued a day`}</dd>
        <dt>A run takes</dt>
        <dd>{`${span(m.meanSeconds)} on average, ${span(m.baseSeconds)} alone`}</dd>
        <dt>Sharing</dt>
        <dd>{m.slowdownWhy}</dd>
        <dt>Failures</dt>
        <dd>{`${percent(m.failureShare, 1)} of runs failed or timed out, and ${percent(m.wastedShare, 1)} of worker time went on them`}</dd>
      </dl>
    </>
  );
}

const figures: readonly { readonly key: "runsPerDay" | "costPerDay" | "ticketsPerDay" | "meanWaitSeconds"; readonly name: string; readonly show: (value: number) => string }[] = [
  { key: "runsPerDay", name: "Runs a day", show: (v) => v.toFixed(1) },
  { key: "ticketsPerDay", name: "Tickets a day", show: (v) => v.toFixed(2) },
  { key: "costPerDay", name: "Cost a day", show: usd },
  { key: "meanWaitSeconds", name: "Wait for a slot", show: span },
];

function Backtest({ report }: { readonly report: FleetReport }) {
  const { cuts, meanAbsError, measured } = report.backtest;
  return (
    <>
      <h3>Checked against what happened</h3>
      <p>{`The model is made as of an earlier moment from the ${report.windowDays} days before it, and set beside the ${report.horizonDays} days after. The slots it is made for are the most runs seen at once then, since the control plane keeps no history of how many were connected.`}</p>
      <p>{meanAbsError === null ? "No error could be measured: no earlier moment had enough records." : `Mean error over ${measured} ${measured === 1 ? "figure" : "figures"}: ${percent(meanAbsError, 1)}, ignoring its sign.`}</p>
      {cuts.map((cut) => (
        <Cut key={cut.cut} cut={cut} />
      ))}
    </>
  );
}

function Cut({ cut }: { readonly cut: FleetCut }) {
  const heading = `${new Date(cut.cut).toLocaleDateString()} to ${new Date(cut.ends).toLocaleDateString()}`;
  if (cut.refused !== null) {
    return (
      <section aria-label={heading}>
        <h4>{heading}</h4>
        <p>{`Not predicted: ${cut.refused.reason}.`}</p>
      </section>
    );
  }
  return (
    <section aria-label={heading}>
      <h4>{`${heading}, for ${cut.slots} ${cut.slots === 1 ? "slot" : "slots"}`}</h4>
      <TableScroll>
        <table>
          <thead>
            <tr>
              <th>Figure</th>
              <th>Predicted</th>
              <th>Happened</th>
              <th>Error</th>
            </tr>
          </thead>
          <tbody>
            {figures.map((f) => {
              const e: FleetError | null = cut[f.key];
              return (
                <tr key={f.key}>
                  <td>{f.name}</td>
                  <td>{e?.predicted == null ? "-" : f.show(e.predicted)}</td>
                  <td>{e?.actual == null ? "-" : f.show(e.actual)}</td>
                  <td>{errorWords(e)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </TableScroll>
    </section>
  );
}
