import { useState } from "react";
import type { Client, TicketDetail } from "../api";
import { amount, when } from "../format";
import { runWord } from "../runwords";
import { compactTokens, ranked, share, spendLines, totalOf } from "../spend";
import { RankedBars } from "../RankedBars";
import { labelsOf, timelineOf } from "../timeline";
import { CancelRun } from "../CancelRun";
import { TableScroll } from "../TableScroll";
import { Link } from "../Link";
import { runPath } from "../route";

export function RunsPanel({
  client,
  detail,
  now,
  stepOf,
  changed,
}: {
  readonly client: Client;
  readonly detail: TicketDetail;
  readonly now: number;
  readonly stepOf: (runId: string) => string | null;
  /** Called when something done to a run changes what the page shows of it. */
  readonly changed: () => void;
}) {
  const labels = labelsOf(detail.workloads);
  const { lanes, axis } = timelineOf(detail.workloads, now, detail.pullRequest?.state === "merged");
  const [view, setView] = useState<"time" | "tokens">("time");
  const lines = ranked(spendLines(detail.workloads), "tokens");
  const total = totalOf(lines);
  return (
    <section className="panel" aria-labelledby="runs-heading">
      <div className="rh">
        <h3 id="runs-heading">Runs</h3>
        <div className="tg" role="group" aria-label="Show runs by">
          <button type="button" aria-pressed={view === "time"} onClick={() => setView("time")}>
            Time
          </button>
          <button type="button" aria-pressed={view === "tokens"} onClick={() => setView("tokens")}>
            Tokens
          </button>
        </div>
      </div>
      <p className="small">A run is one attempt by an agent. The ticket's stage is above.</p>
      {view === "tokens" && (
        <>
          {lines.length === 0 ? (
            <p>No run has used any tokens yet.</p>
          ) : (
            <>
              <RankedBars
                label="Runs by tokens"
                bars={lines.map((line) => ({
                  key: line.id,
                  label: stepOf(line.id) === null ? line.label : <a href={`#${stepOf(line.id)}`}>{line.label}</a>,
                  width: share(line.tokens, lines[0]?.tokens ?? 0),
                  value: (
                    <>
                      <b>{compactTokens(line.tokens)}</b> tokens <span>{`· ${amount("usd", line.usd)}`}</span>
                      {line.running && <span>{" · running, so far"}</span>}
                    </>
                  ),
                }))}
              />
              <p className="foot small">
                {`Total ${compactTokens(total.tokens)} tokens · ${amount("usd", total.usd)}. The dollars are what the ledger recorded for each run.`}
              </p>
            </>
          )}
        </>
      )}
      <div className="lanes" role="list" hidden={view !== "time"}>
        {lanes.map((lane) => (
          <div className="lane" role="listitem" key={lane.id} data-lane={lane.id}>
            <span className="lbl">
              {stepOf(lane.id) === null ? lane.label : <a href={`#${stepOf(lane.id)}`}>{lane.label}</a>}
            </span>
            <div className="rail">
              {lane.gap !== null && (
                <span className="brk" style={{ left: `${lane.gap.left}%` }}>
                  {lane.gap.text}
                </span>
              )}
              <span
                className="bar"
                data-tone={lane.state.tone}
                style={{ left: `${lane.left}%`, width: `${lane.width}%` }}
              />
            </div>
            <span className="small" title={lane.state.meaning}>
              {lane.duration} · {lane.state.word}
            </span>
          </div>
        ))}
      </div>
      <div className="axis" aria-hidden="true" hidden={view !== "time"}>
        <div />
        <div className="ticks">
          {axis.ticks.map((tick) => (
            <span key={tick.label} style={{ left: `${tick.left}%` }}>
              {tick.label}
            </span>
          ))}
        </div>
        <div />
      </div>
      <TableScroll>
        <table aria-label="Runs in a table">
          <thead>
            <tr>
              <th>Kind</th>
              <th>State</th>
              <th>Approved by</th>
              <th>Made</th>
              <th>Started</th>
              <th>Finished</th>
              <th>Action</th>
            </tr>
          </thead>
          <tbody>
            {detail.workloads.map((run) => (
              <tr key={run.id}>
                <td>
                  <Link to={runPath(run.id)}>{run.kind}</Link>
                </td>
                <td>
                  <span className="state" data-state={run.state} title={runWord(run.state).meaning}>
                    {runWord(run.state).word}
                  </span>
                </td>
                <td>{run.approvedBy ?? "-"}</td>
                <td>{when(run.createdAt)}</td>
                <td>{when(run.startedAt)}</td>
                <td>{when(run.finishedAt)}</td>
                <td>
                  <CancelRun client={client} runId={run.id} state={run.state} label={labels.get(run.id) ?? run.kind} onChanged={changed} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </TableScroll>
    </section>
  );
}
