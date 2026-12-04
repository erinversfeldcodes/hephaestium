import { useState, type ReactNode } from "react";
import type { Client, Gate, Needs, Question, ReplyResult, TicketDetail, TicketSummary, Verdict } from "../api";
import { Copyable } from "../Copyable";
import { ago, unsnake } from "../format";
import { isJudgingKind } from "../runwords";
import { Shown, useRemote } from "../useRemote";

/**
 * What a ticket needs from a person, above everything else on its page: the question a run
 * stopped to ask, with a box to answer it as the person who is signed in; or why the ticket
 * failed, what the failed gate said and what the person can do about it. A ticket that needs
 * nothing has no panel, and neither has one whose question or row cannot be read: the rest of
 * the page still shows.
 */
export function NeedsPanel({
  client,
  detail,
  summary,
  verdict,
  now,
}: {
  readonly client: Client;
  readonly detail: TicketDetail;
  /** The board's row for the ticket, which says what it asks of a person; undefined until read. */
  readonly summary: TicketSummary | undefined;
  /** The ticket's latest verdict, once read. */
  readonly verdict: Verdict | undefined;
  readonly now: number;
}) {
  const asked = useRemote(() => client.question(detail.repository, detail.number), [client, detail.repository, detail.number]);

  if (asked.kind === "loaded" && asked.value !== null) {
    return <Asking client={client} detail={detail} question={asked.value} verdict={verdict} now={now} />;
  }
  const needs = summary?.needs ?? null;
  if (summary === undefined || needs === null) return null;
  switch (needs.kind) {
    case "failure":
      return <Failing client={client} detail={detail} summary={summary} needs={needs} />;
    case "cancelled":
      return (
        <Shell title="Cancelled: nothing is queued" why="The ticket's newest run was cancelled, and nothing restarts it by itself.">
          <WhatYouCanDo detail={detail} lead="Run it again" />
        </Shell>
      );
    case "verdict":
      return (
        <Shell title={`Judged: ${unsnake(needs.verdict)}`} why="A person decides whether the ticket closes.">
          {needs.holding.length > 0 && (
            <ul className="steps">
              {needs.holding.map((reason) => (
                <li key={reason}>{reason}</li>
              ))}
            </ul>
          )}
          <p className="small">
            <a href="#verdict">See the verdict</a>
          </p>
        </Shell>
      );
    case "question":
      return null;
  }
}

function Shell({ title, why, children }: { readonly title: string; readonly why: string; readonly children: ReactNode }) {
  return (
    <section className="needs-panel" aria-labelledby="needs-heading">
      <h3 id="needs-heading">{title}</h3>
      <p className="why">{why}</p>
      {children}
    </section>
  );
}

/** How many of a verdict's requirements are met, in words: "3 of 4 requirements met". */
export function metWords(verdict: Verdict): string {
  const met = verdict.requirements.filter((r) => r.status === "met").length;
  return `${met} of ${verdict.requirements.length} requirements met`;
}

type Sending =
  | { readonly kind: "writing" }
  | { readonly kind: "sending" }
  | { readonly kind: "refused"; readonly result: ReplyResult }
  | { readonly kind: "sent" };

function Asking({
  client,
  detail,
  question,
  verdict,
  now,
}: {
  readonly client: Client;
  readonly detail: TicketDetail;
  readonly question: Question;
  readonly verdict: Verdict | undefined;
  readonly now: number;
}) {
  const [text, setText] = useState("");
  const [state, setState] = useState<Sending>({ kind: "writing" });
  const asker = detail.workloads.find((run) => run.id === question.workload);
  // A question asked by a judging step is about what the verdict found; no other says what it is about.
  const afterJudging = asker !== undefined && isJudgingKind(asker.kind);

  async function send() {
    if (state.kind === "sending" || text.trim() === "") return;
    setState({ kind: "sending" });
    let result: ReplyResult;
    try {
      result = await client.reply(question.repository, question.ticket, text.trim());
    } catch {
      result = { commented: false, approved: false, error: "The control plane could not be reached, and nothing was changed." };
    }
    setState(result.error === null ? { kind: "sent" } : { kind: "refused", result });
  }

  return (
    <section className="needs-panel" aria-labelledby="needs-heading">
      <h3 id="needs-heading">Needs your answer</h3>
      <p className="why">
        {question.askedAt === null ? "Asked at an unknown time." : `Asked ${ago(Date.parse(question.askedAt), now)}.`}
      </p>
      {afterJudging && (
        <>
          <div className="lbl">In response to</div>
          <p className="in-response">
            The ticket's verdict{verdict === undefined ? "" : `: ${metWords(verdict)}`}. <a href="#verdict">See the verdict</a>
          </p>
        </>
      )}
      <div className="lbl">The question</div>
      <blockquote style={{ whiteSpace: "pre-wrap" }}>{question.question}</blockquote>
      {question.earlierAnswer !== null && (
        <>
          <div className="lbl">This was answered before, and the agent asked it again. The answer given then</div>
          <blockquote style={{ whiteSpace: "pre-wrap" }}>{question.earlierAnswer}</blockquote>
        </>
      )}

      {state.kind === "sent" ? (
        <p role="status">Sent. Your answer was posted on the ticket, and you approved it again as yourself.</p>
      ) : (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void send();
          }}
        >
          <label htmlFor="answer" className="lbl">
            Your answer
          </label>
          <textarea
            id="answer"
            value={text}
            onChange={(event) => setText(event.target.value)}
            rows={5}
            maxLength={8000}
            disabled={state.kind === "sending"}
          />
          <div className="btns">
            <button type="submit" className="primary" disabled={state.kind === "sending" || text.trim() === ""}>
              {state.kind === "sending" ? "Sending" : "Send answer"}
            </button>
            <span className="small">Posted on the issue as you. The next step starts when it lands.</span>
          </div>
          {state.kind === "refused" && (
            <p role="alert">
              {state.result.error}
              {state.result.commented && !state.result.approved ? " Your comment was posted but the ticket is not approved." : ""}
            </p>
          )}
        </form>
      )}
    </section>
  );
}

const failedStates = ["failed", "timed_out", "cancelled"];

function Failing({
  client,
  detail,
  summary,
  needs,
}: {
  readonly client: Client;
  readonly detail: TicketDetail;
  readonly summary: TicketSummary;
  readonly needs: Extract<Needs, { kind: "failure" }>;
}) {
  // What a ticket's failure names is a gate when the latest run of its own stopped at one, and a step otherwise.
  const own = summary.runs.filter((run) => run.kind !== "review").at(-1);
  const atGate = own?.failedGate === needs.step;
  const failed = [...detail.workloads].reverse().find((run) => run.kind !== "review" && failedStates.includes(run.state));
  const gates = useRemote<readonly Gate[]>(
    () => (failed === undefined || !atGate ? Promise.resolve([]) : client.gates(failed.id)),
    [client, failed?.id, atGate],
  );
  const times = needs.runs === 1 ? "The last run" : `The last ${needs.runs} runs in a row`;

  return (
    <Shell
      title={atGate ? `Failed at a gate: ${needs.step}` : `Failed: the ${needs.step} run`}
      why={atGate ? `${times} stopped at this gate.` : `${times} of this step failed.`}
    >
      {atGate ? (
        <>
          <div className="lbl">What the gate said</div>
          <Shown state={gates}>
            {(all) => {
              const gate = all.find((g) => g.name === needs.step);
              if (gate === undefined || gate.output === null || gate.output === "") {
                return <p className="small">The gate's output was not kept.</p>;
              }
              return (
                <>
                  <pre aria-label={`Output of ${gate.name}`}>{gate.output}</pre>
                  {gate.omittedLines > 0 && (
                    <p className="small">{`${gate.omittedLines} earlier ${gate.omittedLines === 1 ? "line is" : "lines are"} left out.`}</p>
                  )}
                  {gate.exitCode !== null && <p className="small">{`It exited with code ${gate.exitCode}.`}</p>}
                </>
              );
            }}
          </Shown>
        </>
      ) : (
        <p className="small">
          What stopped the run is in <a href="#history">how it went</a>, where what the agent said is read when you ask.
        </p>
      )}
      <WhatYouCanDo detail={detail} lead="Or give it another go" />
    </Shell>
  );
}

function WhatYouCanDo({ detail, lead }: { readonly detail: TicketDetail; readonly lead: string }) {
  const command = `gh issue edit ${detail.number} --repo ${detail.repository} --add-label heph:ready`;
  return (
    <>
      <div className="lbl">What you can do</div>
      <ul className="steps">
        <li>
          Fix it by hand on the branch and push; the checks run again.{" "}
          {detail.pullRequest !== null && (
            <a href={detail.pullRequest.url} rel="noreferrer noopener">
              Open the pull request ↗
            </a>
          )}
        </li>
        <li>
          {lead}: add the label <code className="cmd">heph:ready</code> to the issue, which starts a fresh run.{" "}
          {detail.url !== null && (
            <a href={detail.url} rel="noreferrer noopener">
              Open the issue ↗
            </a>
          )}
        </li>
      </ul>
      <Copyable label="Label command" text={command} />
    </>
  );
}
