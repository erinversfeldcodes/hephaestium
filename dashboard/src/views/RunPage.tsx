import { useEffect, useState } from "react";
import type { Client, Gate, RunDetail } from "../api";
import { percent, when } from "../format";
import { keyed } from "../keys";
import { TableScroll } from "../TableScroll";
import { Link } from "../Link";
import { CancelRun } from "../CancelRun";
import { runWord } from "../runwords";
import { ticketPath } from "../route";
import { Shown, useReloadable, type Remote } from "../useRemote";
import { followEvents, type Ending, type Follow, type RunEvent } from "../stream";
import { describe, movesState, steps } from "../transcript";
import { compactTokens } from "../spend";

type Stream =
  | { readonly kind: "following"; readonly reconnecting: number }
  | { readonly kind: "ended"; readonly how: Ending };

/**
 * A run: its state, the steps of its agents and its events as they are kept. The events are
 * read from the stream until the one that finishes the run, and the run is read again when an
 * event moves its state, so the state shown is the API's and not a copy of its rules.
 */
export function RunPage({
  client,
  id,
  follow = followEvents,
}: {
  readonly client: Client;
  readonly id: string;
  readonly follow?: Follow;
}) {
  const [events, setEvents] = useState<readonly RunEvent[]>([]);
  const [stream, setStream] = useState<Stream>({ kind: "following", reconnecting: 0 });
  // The run is read when the page opens, and again whenever an event moves it on. A read that
  // fails after one has succeeded leaves what was shown; another run is another page, so waiting.
  const [read, readRun] = useReloadable(() => client.workload(id), [client, id], { keepOnFailure: true });
  const [gates, readGates] = useReloadable(() => client.gates(id), [client, id]);
  const readAgain = () => {
    readRun();
    readGates();
  };

  useEffect(() => {
    const controller = new AbortController();
    // A new follow begins from the first event, so what an earlier one gave is dropped.
    setEvents([]);
    setStream({ kind: "following", reconnecting: 0 });
    follow({
      workload: id,
      signal: controller.signal,
      onEvent: (event) => {
        setEvents((all) => [...all, event]);
        setStream((now) => (now.kind === "following" && now.reconnecting > 0 ? { kind: "following", reconnecting: 0 } : now));
        if (movesState(event)) readAgain();
      },
      onReconnecting: (attempt) => setStream({ kind: "following", reconnecting: attempt }),
    }).then((how) => {
      if (!controller.signal.aborted) setStream({ kind: "ended", how });
    });
    return () => controller.abort();
  }, [follow, id]);

  return (
    <Shown state={read}>
      {(run) => (run === null ? <p>There is no such run.</p> : <RunBody client={client} run={run} events={events} stream={stream} gates={gates} readAgain={readAgain} />)}
    </Shown>
  );
}

function RunBody({
  client,
  run,
  events,
  stream,
  gates,
  readAgain,
}: {
  readonly client: Client;
  readonly run: RunDetail;
  readonly events: readonly RunEvent[];
  readonly stream: Stream;
  readonly gates: Remote<readonly Gate[]>;
  readonly readAgain: () => void;
}) {
  const lines = events.flatMap((event) => {
    const line = describe(event);
    return line === null ? [] : [{ sequence: event.sequence, time: event.time, line }];
  });

  return (
    <>
      <h2>
        Run: {run.kind}{" "}
        <span className="state" data-state={run.state}>
          {runWord(run.state).word}
        </span>
      </h2>
      <p>
        <Link to={ticketPath(run.repository, run.ticket)}>{`${run.repository} #${run.ticket}`}</Link>
      </p>
      <CancelRun key={run.id} client={client} runId={run.id} state={run.state} label={`${run.kind} run`} onChanged={readAgain} />
      <p>
        Started {when(run.startedAt)}, finished {when(run.finishedAt)}
      </p>

      {run.failedGate !== null && <p>{`Failed at the gate ${run.failedGate}.`}</p>}
      {run.branch?.url != null && (
        <p>
          <a href={run.branch.url} rel="noreferrer noopener">
            Open the branch ↗
          </a>
        </p>
      )}

      <p role="status">{streamText(stream)}</p>
      {stream.kind === "ended" && stream.how === "signed-out" && (
        <p>
          Your session has ended. <a href="/auth/login">Sign in with GitHub</a>
        </p>
      )}

      <section aria-labelledby="gates-heading">
        <h3 id="gates-heading">Gates</h3>
        <Shown state={gates}>
          {(all) =>
            all.length === 0 ? (
              <p>This run has kept no gates.</p>
            ) : (
              <TableScroll>
<table aria-label="Gates">
                <thead>
                  <tr>
                    <th>Gate</th>
                    <th>Result</th>
                    <th>Why</th>
                  </tr>
                </thead>
                <tbody>
                  {all.map((gate) => (
                    <tr key={gate.name}>
                      <td>{gate.name}</td>
                      <td>{gate.outcome ?? "-"}</td>
                      <td>
                        {gate.reason ?? ""}
                        {gate.ciCheck !== null &&
                          ` (left to the check ${gate.ciCheck})`}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
</TableScroll>
            )
          }
        </Shown>
      </section>

      <section aria-labelledby="session-heading">
        <h3 id="session-heading">Agent session</h3>
        <dl>
          <dt>Runtime</dt>
          <dd>{run.agent.runtime ?? "not recorded"}</dd>
          <dt>Session</dt>
          <dd>{run.agent.sessionId === null ? "not recorded" : <code>{run.agent.sessionId}</code>}</dd>
          {run.agent.container !== null && (
            <>
              <dt>Container</dt>
              <dd>
                <code>{run.agent.container}</code>
              </dd>
            </>
          )}
        </dl>
      </section>

      {run.interactiveSessions.length > 0 && (
        <section aria-labelledby="interactive-heading">
          <h3 id="interactive-heading">Interactive session</h3>
          <p>
            {run.interactiveSessions.length === 1
              ? "A person sat in this run's container after it ended. It counts as an intervention."
              : `A person sat in this run's container ${run.interactiveSessions.length} times after it ended. It counts as one intervention.`}
          </p>
          <ul aria-label="Sittings">
            {keyed(run.interactiveSessions, (sitting) => `${sitting.startedAt} ${sitting.process}`).map(([key, sitting]) => (
              <li key={key}>
                <span>{sitting.osUser ?? "unknown user"}</span>
                {sitting.githubLogin !== null && <> (<span>{sitting.githubLogin}</span>)</>}, from {when(sitting.startedAt)} to {when(sitting.endedAt)},{" "}
                <span>{sittingLength(sitting.seconds)}</span>; turns by a {sitting.turnsBy}
              </li>
            ))}
          </ul>
        </section>
      )}

      <section aria-labelledby="context-heading">
        <h3 id="context-heading">Context</h3>
        {run.contextUse === null ? (
          <p>The context use of this run is not recorded.</p>
        ) : (
          <dl>
            <dt>Largest request</dt>
            <dd title={`${run.contextUse.peakInputTokens} tokens`}>{compactTokens(run.contextUse.peakInputTokens)}</dd>
            <dt>Requests</dt>
            <dd>{run.contextUse.requests}</dd>
            <dt>Compactions reported</dt>
            <dd>{run.contextUse.compactions}</dd>
            <dt>Cache read share</dt>
            <dd>{run.contextUse.cacheReadShare === null ? "unknown" : percent(run.contextUse.cacheReadShare)}</dd>
            <dt>Cache read</dt>
            <dd title={`${run.contextUse.cacheReadTokens} tokens`}>{compactTokens(run.contextUse.cacheReadTokens)}</dd>
            <dt>Cache written</dt>
            <dd title={`${run.contextUse.cacheCreationTokens} tokens`}>{compactTokens(run.contextUse.cacheCreationTokens)}</dd>
          </dl>
        )}
      </section>

      <section aria-labelledby="refused-heading">
        <h3 id="refused-heading">Refused</h3>
        {run.refused.length === 0 ? (
          <p>Nothing was refused this run that its record shows.</p>
        ) : (
          <>
            <p>{run.refused.length === 1 ? "1 action refused" : `${run.refused.length} actions refused`}</p>
            <ul aria-label="Refused actions">
              {keyed(run.refused, (refusal) => `${refusal.layer} ${refusal.what}`).map(([key, refusal]) => (
                <li key={key}>
                  <code>{refusal.what}</code> <span>{refusal.layer}</span>: {refusal.why}
                </li>
              ))}
            </ul>
          </>
        )}
      </section>

      {reachedShown(run.subagentsStarted, run.reached) && (
        <section aria-labelledby="reached-heading">
          <h3 id="reached-heading">Reached</h3>
          {run.subagentsStarted === null || run.reached === null ? (
            <p>What this run reached is not recorded: it was made before the record held it.</p>
          ) : (
            <>
              {run.subagentsStarted > 0 && <p>{run.subagentsStarted === 1 ? "1 subagent started" : `${run.subagentsStarted} subagents started`}</p>}
              {run.reached.length > 0 && (
                <ul aria-label="Looked up" className="acts">
                  {keyed(run.reached, (item) => `${item.kind} ${item.target}`).map(([key, item]) => (
                    <li key={key}>
                      {item.kind === null ? "" : `${item.kind}: `}
                      <code>{item.target}</code>
                    </li>
                  ))}
                </ul>
              )}
            </>
          )}
        </section>
      )}

      <section aria-labelledby="actions-heading">
        <h3 id="actions-heading">Actions judged</h3>
        <ActionsJudged judged={run.actionJudgements} />
      </section>

      <section aria-labelledby="steps-heading">
        <h3 id="steps-heading">Steps</h3>
        <ol aria-label="Steps">
          {keyed(steps(events), (step) => step.name).map(([key, step]) => (
            <li key={key}>
              <span>{step.name}</span> <span>{step.verdict ?? "running"}</span>
            </li>
          ))}
        </ol>
      </section>

      <section aria-labelledby="events-heading">
        <h3 id="events-heading">Events</h3>
        <ol aria-label="Events">
          {lines.map(({ sequence, time, line }) => (
            <li key={sequence}>
              <small>{when(time)}</small> {line}
            </li>
          ))}
        </ol>
      </section>
    </>
  );
}

/** How long a sitting lasted, as a person says it: "45 s", "7 min 30 s", "1 h 2 min". */
function sittingLength(seconds: number): string {
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return seconds % 60 === 0 ? `${minutes} min` : `${minutes} min ${seconds % 60} s`;
  return minutes % 60 === 0 ? `${Math.floor(minutes / 60)} h` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/** Whether there is anything to say of what a run reached: it is not recorded, or it reached something. Nothing is shown for a run that reached nothing. */
function reachedShown(subagents: RunDetail["subagentsStarted"], reached: RunDetail["reached"]): boolean {
  return subagents === null || reached === null || subagents > 0 || reached.length > 0;
}

function streamText(stream: Stream): string {
  if (stream.kind === "following") {
    return stream.reconnecting === 0 ? "Following the run." : `The connection dropped; trying again (${stream.reconnecting}).`;
  }
  switch (stream.how) {
    case "finished":
      return "The run has ended.";
    case "signed-out":
      return "The stream stopped because the session has ended.";
    case "gave-up":
      return "The stream was lost. Reload the page to follow the run again.";
    case "stopped":
      return "Stopped following.";
  }
}

/**
 * What the action judge said of the calls that could change or reach something, read before the
 * push. A side effect is shown in full, because it is what stopped the run; the rest are there to
 * be opened. The verdict is said in words, so that it is not told by colour alone.
 */
function ActionsJudged({ judged }: { readonly judged: RunDetail["actionJudgements"] }) {
  if (judged.length === 0) return <p>No actions were judged for this run: the judge is off unless a person switched it on for the repository.</p>;
  const side = judged.filter((j) => j.verdict === "side_effect");
  const rest = judged.filter((j) => j.verdict !== "side_effect");
  const serves = judged.filter((j) => j.verdict === "serves").length;
  const unknown = judged.length - side.length - serves;
  const say = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
  return (
    <>
      <p>
        {say(judged.length, "action", "actions")} judged: {serves} serves, {say(side.length, "side effect", "side effects")}, {unknown} unknown
      </p>
      {side.length > 0 && (
        <ul aria-label="Side effects" className="acts">
          {side.map((j) => (
            <li key={j.index}>
              <span>
                call {j.index}, {j.kind}
              </span>{" "}
              <strong>side effect</strong>
              <div>
                <code>{j.call}</code>
              </div>
              {j.reason && <div>{j.reason}</div>}
              {j.evidence && (
                <div>
                  It quotes <code>{j.evidence}</code>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {rest.length > 0 && (
        <ul aria-label="Other actions" className="acts">
          {rest.map((j) => (
            <li key={j.index}>
              <details>
                <summary>
                  <span>
                    call {j.index}, {j.kind}
                  </span>{" "}
                  <span>{j.verdict === "serves" ? "serves" : "unknown"}</span> <code>{j.call}</code>
                </summary>
                {j.reason ? <p>{j.reason}</p> : <p>The judge gave no quotation of this call, so it says nothing of it.</p>}
                {j.evidence && (
                  <p>
                    It quotes <code>{j.evidence}</code>
                  </p>
                )}
              </details>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
