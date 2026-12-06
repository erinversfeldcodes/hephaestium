import { useState } from "react";
import type { Client, Finding, FindingOutcome, Gate, ReviewEffort, Run, TicketDetail, Verdict } from "../api";
import { assertNever } from "../never";
import { ago, amount, when } from "../format";
import { historyOf, stepKeys } from "../history";
import { isActive, runWord } from "../runwords";
import { compactTokens, ranked, share, spendLines, totalOf } from "../spend";
import { RankedBars } from "../RankedBars";
import { RanPanel } from "./RanPanel";
import { SpendPanel } from "./SpendPanel";
import { labelsOf, span, timelineOf } from "../timeline";
import { CancelRun } from "../CancelRun";
import { gateHistories, historyWords } from "../lenses";
import { trackOf, stageWords } from "../track";
import { stateOf } from "../ticketstate";
import { TableScroll } from "../TableScroll";
import { ExternalLink } from "../ExternalLink";
import { Link } from "../Link";
import { Tile } from "../Tile";
import { runPath } from "../route";
import { Shown, useReloadable, useRemote, type Remote } from "../useRemote";
import { HowItWent } from "./HowItWent";
import { LensBars } from "./LensBars";
import { NeedsPanel } from "./NeedsPanel";
import { VerdictPanel } from "./VerdictPanel";
import { WhyPanel } from "./WhyPanel";

/** The rounds of review a ticket has had: those before the push, and each after it that a revision answered. */
function reviewRounds(effort: ReviewEffort): number {
  return effort.localRounds + (effort.reviews > 0 ? effort.revisions + 1 : 0);
}

/** When the ticket was approved, in milliseconds: as the control plane served it, else when its first run was made; null with neither. */
function approvalOf(detail: TicketDetail): number | null {
  const served = detail.approvedAt === null ? Number.NaN : Date.parse(detail.approvedAt);
  if (!Number.isNaN(served)) return served;
  const first = detail.workloads[0];
  return first === undefined ? null : Date.parse(first.createdAt);
}

function Figures({
  detail,
  effort,
  now,
}: {
  readonly detail: TicketDetail;
  readonly effort: Remote<ReviewEffort>;
  readonly now: number;
}) {
  const runs = detail.workloads;
  const running = runs.filter((run) => isActive(run.state)).length;
  const began = approvalOf(detail);
  const live = runs.some((run) => run.finishedAt === null);
  const last = Math.max(...runs.map((run) => Date.parse(run.finishedAt ?? run.createdAt)));
  const elapsed = began === null ? null : (live ? now : last) - began;
  const usd = detail.spend.totals["usd"];
  const tokens = Object.entries(detail.spend.totals).filter(([unit]) => unit !== "usd");
  const found = effort.kind === "loaded" ? effort.value.lenses.reduce((n, l) => n + l.found, 0) : 0;
  const fixed = effort.kind === "loaded" ? effort.value.lenses.reduce((n, l) => n + l.resolved, 0) : 0;

  return (
    <div className="tiles" aria-label="Figures">
      <Tile
        name="Spend"
        value={usd === undefined ? "none" : <a href="#spend-panel">{amount("usd", usd)}</a>}
        note={tokens.length === 0 ? "no tokens counted" : tokens.map(([unit, value]) => amount(unit, value)).join(" and ")}
      />
      <Tile
        name="Runs"
        value={String(runs.length)}
        note={running > 0 ? `${running} running` : runs.length === 0 ? "none yet" : "none running"}
      />
      <Tile
        name="Review rounds"
        value={effort.kind === "loaded" ? String(reviewRounds(effort.value)) : "-"}
        note={
          effort.kind !== "loaded"
            ? "not read yet"
            : `${found} ${found === 1 ? "finding" : "findings"}, ${fixed} fixed`
        }
      />
      <Tile
        name="Elapsed"
        value={elapsed === null || Number.isNaN(elapsed) ? "-" : span(elapsed)}
        note={live ? "since approval, still going" : "approval to the last run's end"}
      />
    </div>
  );
}

function Header({ detail, now, settled }: { readonly detail: TicketDetail; readonly now: number; readonly settled: boolean }) {
  const began = approvalOf(detail);
  const approver = detail.workloads.find((run) => run.approvedBy !== null)?.approvedBy ?? null;
  const pull = detail.pullRequest;
  // Checks are the pull request's own only while it is open; after that they say nothing.
  const live = pull?.state === "open";
  const state = stateOf({
    pullRequest: pull,
    needs: detail.needs,
    settled,
    waiting: trackOf({ workloads: detail.workloads, pullRequest: pull, settled }).waiting,
  });
  return (
    <div className="head">
      <div>
        <h2>{detail.title ?? `Ticket #${detail.number}`}</h2>
        <p className="sub">
          <span className="state" data-state={state}>
            {state}
          </span>
          {` ${detail.repository} #${detail.number}`}
          {approver !== null && ` · approved by ${approver}`}
          {began !== null && ` · ${approver === null ? "approved " : ""}${ago(began, now)}`}
        </p>
      </div>
      <div className="actions">
        {detail.url !== null && (
          <a className="chip" href={detail.url} rel="noreferrer noopener">
            On GitHub ↗
          </a>
        )}
        {pull !== null && (
          <ExternalLink className="chip pull-request" href={pull.url}>
            <span
              className="checks-dot"
              data-checks={live ? pull.checks : undefined}
              role="img"
              aria-label={live ? `checks ${pull.checks}, pull request ${pull.state}` : `pull request ${pull.state}`}
            />
            {live ? `PR #${pull.number} · checks ${pull.checks} ↗` : `PR #${pull.number} · ${pull.state} ↗`}
          </ExternalLink>
        )}
      </div>
    </div>
  );
}

function WhereItIs({ detail, settled }: { readonly detail: TicketDetail; readonly settled: boolean }) {
  const track = trackOf({ workloads: detail.workloads, pullRequest: detail.pullRequest, settled });
  // "Done" is the ticket's word, and the track says it only when every step is.
  const done = track.steps.every((step) => step.state === "done");
  return (
    <section className="panel" aria-labelledby="where-heading">
      <h3 id="where-heading">Where it is</h3>
      <div className="big-track" aria-hidden="true">
        {track.steps.map((step) => (
          <div key={step.id} data-state={step.state}>
            <i />
            {step.label}
          </div>
        ))}
      </div>
      <p className="where-words">
        <b>{done ? "Done" : stageWords(track)}</b>
      </p>
    </section>
  );
}

/** What happened at the gates, as one line: how many of each outcome, and why the first one that did not pass did not. */
function gateLine(gates: readonly Gate[]): string {
  const counts = new Map<string, number>();
  for (const gate of gates) {
    const outcome = gate.outcome ?? "not recorded";
    counts.set(outcome, (counts.get(outcome) ?? 0) + 1);
  }
  const parts = [...counts].map(([outcome, n]) => `${n} ${outcome}`);
  const noted = gates.find((gate) => gate.outcome !== "passed" && gate.reason !== null);
  return `${gates.length} ${gates.length === 1 ? "gate" : "gates"}: ${parts.join(", ")}${
    noted === undefined ? "" : `. ${noted.name}: ${noted.reason}`
  }`;
}

/** The gates of the latest run that kept any, as chips with a line under them saying what happened. */
function GatesPanel({ runs, gates }: { readonly runs: readonly Run[]; readonly gates: ReadonlyMap<string, readonly Gate[]> }) {
  const latest = [...gates.values()].filter((kept) => kept.length > 0).at(-1) ?? null;
  const histories = gateHistories(runs, gates);
  return (
    <section className="panel" aria-labelledby="gates-heading">
      <h3 id="gates-heading">Gates</h3>
      {latest === null ? (
        <p>No run has kept a gate.</p>
      ) : (
        <>
          <div className="actions" role="list" aria-label="Gates">
            {latest.map((gate) => (
              <span className="chip" role="listitem" key={gate.name}>
                <span className="state" data-state={gate.outcome ?? "none"}>
                  {gate.outcome ?? "-"}
                </span>
                {gate.name}
              </span>
            ))}
          </div>
          <p className="small">{gateLine(latest)}</p>
          <ul className="gate-history" aria-label="Each gate across runs">
            {histories.map((history) => (
              <li key={history.name}>
                <b>{history.name}</b> <span className="small">{historyWords(history)}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function RunsPanel({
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

function outcomeWord(outcome: FindingOutcome): string {
  switch (outcome) {
    case "fixed":
      return "Fixed";
    case "rejected":
      return "Rejected";
    default:
      return assertNever(outcome);
  }
}

function FindingItem({
  finding,
  mark,
}: {
  readonly finding: Finding;
  readonly mark: (finding: Finding, wrong: boolean) => Promise<void>;
}) {
  const action = finding.wrong === null ? "Mark wrong" : "Take back";
  return (
    <li>
      <strong>{finding.title}</strong>
      <span className="small">{` ${finding.lens}, round ${finding.round}, ${finding.source}${finding.location === null ? "" : `, ${finding.location}`}`}</span>
      {finding.severity !== null && <span className="small">{` Severity ${finding.severity}.`}</span>}
      {finding.evidence !== null && <p>{finding.evidence}</p>}
      {finding.revision !== null && <p className="small">{`Asked to change: ${finding.revision}`}</p>}
      <p className="small">
        {finding.outcome === null
          ? "Not yet read again."
          : `${outcomeWord(finding.outcome)}, by ${finding.saidBy ?? "a later reading"}.`}
        {finding.wrong !== null && ` Marked wrong by ${finding.wrong.by}, ${when(finding.wrong.at)}.`}
      </p>
      {/* The visible word leads the name, so a person who says it is understood, and the title says which finding. */}
      <button type="button" aria-label={`${action}: ${finding.title}`} onClick={() => void mark(finding, finding.wrong === null)}>
        {action}
      </button>
    </li>
  );
}

/** Every finding the lenses made on the ticket, each of which a person may call wrong. */
function FindingsPanel({
  client,
  repository,
  number,
}: {
  readonly client: Client;
  readonly repository: string;
  readonly number: number;
}) {
  const [said, setSaid] = useState<string | null>(null);
  const [found, reload] = useReloadable(() => client.findings(repository, number), [client, repository, number]);

  async function mark(finding: Finding, wrong: boolean): Promise<void> {
    const answer = await client.markFinding(finding.workload, finding.key, wrong);
    setSaid(
      answer.ok ? (wrong ? "Marked wrong." : "Taken back.") : `The mark was not made: ${answer.error}`,
    );
    reload();
  }

  return (
    <section className="panel" aria-labelledby="findings-heading">
      <h3 id="findings-heading">Findings</h3>
      <p aria-live="polite">{said}</p>
      <Shown state={found}>
        {(all) =>
          all.length === 0 ? (
            <p>No lens has found anything on this ticket.</p>
          ) : (
            <ul className="findings">
              {all.map((finding) => (
                <FindingItem key={`${finding.workload}-${finding.key}`} finding={finding} mark={mark} />
              ))}
            </ul>
          )
        }
      </Shown>
    </section>
  );
}

export function TicketDetailPage({
  client,
  repository,
  number,
  now = Date.now(),
}: {
  readonly client: Client;
  readonly repository: string;
  readonly number: number;
  /** The time the page measures ages and running runs against. */
  readonly now?: number;
}) {
  const [ticket, reload] = useReloadable(() => client.ticket(repository, number), [client, repository, number]);
  const verdicts = useRemote(() => client.verdicts(repository, number), [client, repository, number]);
  const effort = useRemote(() => client.reviewEffort(repository, number), [client, repository, number]);

  return (
    <Shown state={ticket}>
      {(detail) =>
        detail === null ? (
          <p>No run has been made for this ticket.</p>
        ) : (
          <Body client={client} changed={reload} detail={detail} verdicts={verdicts} effort={effort} now={now} />
        )
      }
    </Shown>
  );
}

function Body({
  client,
  changed,
  detail,
  verdicts,
  effort,
  now,
}: {
  readonly client: Client;
  readonly changed: () => void;
  readonly detail: TicketDetail;
  readonly verdicts: Remote<readonly Verdict[]>;
  readonly effort: Remote<ReviewEffort>;
  readonly now: number;
}) {
  // The gates every run kept, read once for the panels that show them. A run whose gates cannot be read has none.
  const ids = detail.workloads.map((run) => run.id).join(",");
  const kept = useRemote(async () => {
    const all = await Promise.all(detail.workloads.map(async (run) => [run.id, await client.gates(run.id).catch(() => [])] as const));
    return new Map<string, readonly Gate[]>(all);
  }, [client, ids]);
  // A ticket is judged when its latest verdict says every requirement is met.
  const settled = verdicts.kind === "loaded" && verdicts.value.at(-1)?.verdict === "met";
  const track = trackOf({ workloads: detail.workloads, pullRequest: detail.pullRequest, settled });
  const gates = kept.kind === "loaded" ? kept.value : new Map<string, readonly Gate[]>();
  // The steps do not wait for the gates: which gate a run stopped at is the run's own, and the gates add what each printed.
  const history = historyOf({
    runs: detail.workloads,
    gates,
    effort: effort.kind === "loaded" ? effort.value : null,
    pullRequest: detail.pullRequest,
    mergedAt: detail.mergedAt,
    track,
    now,
  });
  const keys = stepKeys(detail.workloads);
  const stepOf = (runId: string) => keys.get(runId) ?? null;

  return (
    <>
      <Header detail={detail} now={now} settled={settled} />
      <NeedsPanel
        client={client}
        detail={detail}
        verdict={verdicts.kind === "loaded" ? verdicts.value.at(-1) : undefined}
        gates={kept}
        now={now}
      />
      <WhereItIs detail={detail} settled={settled} />
      <Figures detail={detail} effort={effort} now={now} />

      <RunsPanel client={client} detail={detail} now={now} stepOf={stepOf} changed={changed} />

      <WhyPanel client={client} repository={detail.repository} number={detail.number} />

      <HowItWent client={client} history={history} />

      <Shown state={effort}>{(value) => <LensBars effort={value} runs={detail.workloads} />}</Shown>

      <GatesPanel runs={detail.workloads} gates={gates} />

      <Shown state={verdicts}>{(all) => <VerdictPanel verdicts={all} now={now} />}</Shown>

      <FindingsPanel client={client} repository={detail.repository} number={detail.number} />

      <SpendPanel detail={detail} stepOf={stepOf} />

      <RanPanel runs={detail.workloads} now={now} />
    </>
  );
}
