import type { Client, Gate, ReviewEffort, TicketDetail, Verdict } from "../api";
import { ago, amount } from "../format";
import { historyOf, stepKeys } from "../history";
import { isActive } from "../runwords";
import { RanPanel } from "./RanPanel";
import { SpendPanel } from "./SpendPanel";
import { span } from "../timeline";
import { trackOf, stageWords } from "../track";
import { stateOf } from "../ticketstate";
import { ExternalLink } from "../ExternalLink";
import { Tile } from "../Tile";
import { Shown, useReloadable, useRemote, type Remote } from "../useRemote";
import { HowItWent } from "./HowItWent";
import { LensBars } from "./LensBars";
import { NeedsPanel } from "./NeedsPanel";
import { StalledPanel } from "./StalledPanel";
import { FollowUpsPanel } from "./FollowUpsPanel";
import { PathsPanel } from "./PathsPanel";
import { VerdictPanel } from "./VerdictPanel";
import { FindingsPanel } from "./FindingsPanel";
import { GatesPanel } from "./GatesPanel";
import { RunsPanel } from "./RunsPanel";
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
    stalled: detail.stalled,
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
      <StalledPanel detail={detail} now={now} />
      <WhereItIs detail={detail} settled={settled} />
      <PathsPanel detail={detail} />
      <FollowUpsPanel detail={detail} />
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
