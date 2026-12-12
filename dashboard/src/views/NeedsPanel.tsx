import { useRef, useState, type ReactNode } from "react";
import type { Branch, Client, Gate, HandOverResult, Needs, Question, ReplyResult, TicketDetail, Verdict } from "../api";
import { Copyable } from "../Copyable";
import { ago } from "../format";
import { isJudgingKind } from "../runwords";
import { Shown, useRemote, type Remote } from "../useRemote";
import { judgedHeadline, metWords, statusWords } from "../verdict";

/**
 * What a ticket needs from a person, above everything else on its page: the question a run
 * stopped to ask, with a box to answer it as the person who is signed in; or why the ticket
 * failed, what the failed gate said and what the person can do about it. A ticket that needs
 * nothing has no panel, and neither has one whose question cannot be read: the rest of the page
 * still shows. What a ticket needs comes with the ticket, so no other page is read for it.
 */
export function NeedsPanel({
  client,
  detail,
  verdict,
  gates,
  now,
}: {
  readonly client: Client;
  readonly detail: TicketDetail;
  /** The ticket's latest verdict, once read. */
  readonly verdict: Verdict | undefined;
  /** The gates each run of the ticket kept, read once by the page. */
  readonly gates: Remote<ReadonlyMap<string, readonly Gate[]>>;
  readonly now: number;
}) {
  const asked = useRemote(() => client.question(detail.repository, detail.number), [client, detail.repository, detail.number]);

  if (asked.kind === "loaded" && asked.value !== null) {
    return <Asking client={client} detail={detail} question={asked.value} verdict={verdict} now={now} />;
  }
  const needs = detail.needs;
  if (needs === null) return null;
  switch (needs.kind) {
    case "failure":
      return <Failing detail={detail} needs={needs} gates={gates} />;
    case "cancelled":
      return (
        <Shell title="Cancelled: nothing is queued" why="The ticket's newest run was cancelled, and nothing restarts it by itself.">
          <WhatYouCanDo detail={detail} lead="Run it again" />
        </Shell>
      );
    case "verdict":
      return (
        <Shell title={judgedHeadline(needs.verdict)} why="A person decides whether the ticket closes.">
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
    case "hand_over":
      return <HandedOver client={client} detail={detail} needs={needs} now={now} />;
    case "question":
      return null;
  }
}

type Answering =
  | { readonly kind: "writing" }
  | { readonly kind: "sending" }
  | { readonly kind: "refused"; readonly error: string }
  | { readonly kind: "sent"; readonly answer: "confirm" | "wrong" };

/**
 * A pull request settle handed to a person instead of revising: what it says, which checks, and the
 * two answers. Confirming says the explanation is right and the pull request is theirs to act on;
 * saying it is wrong needs a reason, which the run that revises the checks is given.
 */
function HandedOver({
  client,
  detail,
  needs,
  now,
}: {
  readonly client: Client;
  readonly detail: TicketDetail;
  readonly needs: Extract<Needs, { kind: "hand_over" }>;
  readonly now: number;
}) {
  const [reason, setReason] = useState("");
  const [state, setState] = useState<Answering>({ kind: "writing" });
  const sending = state.kind === "sending";

  async function answer(given: "confirm" | "wrong") {
    if (sending) return;
    setState({ kind: "sending" });
    let result: HandOverResult;
    try {
      result = await client.answerHandOver(detail.repository, detail.number, given, given === "wrong" ? reason.trim() : "");
    } catch {
      result = { answered: false, error: "The control plane could not be reached, and nothing was changed." };
    }
    setState(result.answered ? { kind: "sent", answer: given } : { kind: "refused", error: result.error ?? "The answer could not be sent." });
  }

  const earlier = needs.answer;
  return (
    <section className="needs-panel" aria-labelledby="needs-heading">
      <h3 id="needs-heading">Handed over to you</h3>
      <p className="why">The pull request was not revised, because a revision could not mend what is wrong with it. Confirm the explanation, or say it is wrong.</p>
      <div className="lbl">What the checks said and why they were not revised</div>
      <blockquote style={{ whiteSpace: "pre-wrap" }}>{needs.text}</blockquote>
      <div className="lbl">The checks</div>
      <ul className="steps">
        {needs.checks.map((check) => (
          <li key={check}>
            <code className="cmd">{check}</code>
          </li>
        ))}
      </ul>
      {detail.pullRequest?.url != null && (
        <p className="small">
          <a href={detail.pullRequest.url} rel="noreferrer noopener">
            Open the pull request ↗
          </a>
        </p>
      )}
      {earlier !== null && (
        <p className="in-response">
          {earlier.by ?? "A person"} {earlier.answer === "confirm" ? "confirmed this" : "said it is wrong"}
          {earlier.at !== null && !Number.isNaN(Date.parse(earlier.at)) ? ` ${ago(Date.parse(earlier.at), now)}` : ""}
          {earlier.reason !== null && earlier.reason !== "" ? `: ${earlier.reason}` : ""}.
        </p>
      )}

      {state.kind === "sent" ? (
        <p role="status">
          {state.answer === "confirm"
            ? "Confirmed. The pull request is yours to act on."
            : "The failing checks will be revised, with your reason in the run's instructions."}
        </p>
      ) : (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (reason.trim() !== "") void answer("wrong");
          }}
        >
          <div className="btns">
            <button type="button" className="primary" disabled={sending} onClick={() => void answer("confirm")}>
              Confirm the explanation
            </button>
            <span className="small">The explanation is right; the pull request stays here for you to merge or close.</span>
          </div>
          <label htmlFor="hand-over-reason" className="lbl">
            Why it is wrong
          </label>
          <textarea
            id="hand-over-reason"
            value={reason}
            onChange={(event) => setReason(event.target.value)}
            rows={4}
            maxLength={8000}
            disabled={sending}
          />
          <div className="btns">
            <button type="submit" disabled={sending || reason.trim() === ""}>
              Say it is wrong
            </button>
            <span className="small">The failing checks are revised, with your reason in the run's instructions.</span>
          </div>
          {state.kind === "refused" && <p role="alert">{state.error}</p>}
        </form>
      )}
    </section>
  );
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
  const box = useRef<HTMLTextAreaElement>(null);
  const asker = detail.workloads.find((run) => run.id === question.workload);
  // A question asked by a judging step is about what the verdict found; no other says what it is about.
  const afterJudging = asker !== undefined && isJudgingKind(asker.kind);

  // The person's own act: the text is what they sent, whether they wrote it or took the agent's.
  async function send(answer: string) {
    if (state.kind === "sending" || answer.trim() === "") return;
    setState({ kind: "sending" });
    let result: ReplyResult;
    try {
      result = await client.reply(question.repository, question.ticket, answer.trim());
    } catch {
      result = { commented: false, approved: false, error: "The control plane could not be reached, and nothing was changed." };
    }
    setState(result.error === null ? { kind: "sent" } : { kind: "refused", result });
  }

  // The requirement the question is about is found in the latest verdict by its text, to link to it.
  const aboutAt = question.about === null ? -1 : (verdict?.requirements.findIndex((r) => r.text === question.about) ?? -1);
  const aboutRequirement = aboutAt >= 0 ? verdict?.requirements[aboutAt] : undefined;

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
            The ticket's verdict{verdict === undefined ? "" : `: ${metWords(verdict)}`}.
            {aboutRequirement !== undefined && ` Requirement ${aboutAt + 1}, ${question.about}, is ${statusWords(aboutRequirement)}.`}{" "}
            <a href="#verdict">See the verdict</a>
          </p>
        </>
      )}
      <div className="lbl">The question</div>
      <blockquote style={{ whiteSpace: "pre-wrap" }}>{question.question}</blockquote>
      {question.about !== null && (
        <>
          <div className="lbl">About the requirement</div>
          <p className="in-response">
            {question.about}
            {aboutAt >= 0 && (
              <>
                {" "}
                <a href={`#req-${aboutAt + 1}`}>{`See requirement ${aboutAt + 1}`}</a>
              </>
            )}
          </p>
        </>
      )}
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
            void send(text);
          }}
        >
          {question.recommended !== null && (
            <>
              <div className="lbl">The agent recommends</div>
              <blockquote style={{ whiteSpace: "pre-wrap" }}>{question.recommended}</blockquote>
              <div className="btns">
                <button type="button" className="primary" disabled={state.kind === "sending"} onClick={() => void send(question.recommended ?? "")}>
                  Send this answer
                </button>
                <button
                  type="button"
                  disabled={state.kind === "sending"}
                  onClick={() => {
                    setText(question.recommended ?? "");
                    box.current?.focus();
                  }}
                >
                  Edit it first
                </button>
                <span className="small">Sent as your answer, posted on the issue as you.</span>
              </div>
            </>
          )}
          <label htmlFor="answer" className="lbl">
            Your answer
          </label>
          <textarea
            id="answer"
            ref={box}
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
  detail,
  needs,
  gates: kept,
}: {
  readonly detail: TicketDetail;
  readonly needs: Extract<Needs, { kind: "failure" }>;
  readonly gates: Remote<ReadonlyMap<string, readonly Gate[]>>;
}) {
  // What a ticket's failure names is a gate when the latest run of its own stopped at one, and a step otherwise.
  const own = detail.workloads.filter((run) => run.kind !== "review").at(-1);
  const atGate = own?.failedGate === needs.step;
  const failed = [...detail.workloads].reverse().find((run) => run.kind !== "review" && failedStates.includes(run.state));
  const gates: Remote<readonly Gate[]> = kept.kind === "loaded" ? { kind: "loaded", value: (failed === undefined ? undefined : kept.value.get(failed.id)) ?? [] } : kept;
  const times = needs.runs === 1 ? "The last run" : `The last ${needs.runs} runs in a row`;

  return (
    <Shell
      title={atGate ? `Failed at a gate: ${needs.step}` : `Failed: the ${needs.step} run`}
      why={atGate ? `${times} stopped at this gate.` : `${times} of this step failed.`}
    >
      {needs.reason !== null && (
        <>
          <div className="lbl">Why it failed</div>
          <p className="reason">{needs.reason}</p>
        </>
      )}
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
  // The branch of the newest run that pushed one: that is where a fix by hand goes.
  const branch: Branch | null = [...detail.workloads].reverse().find((run) => run.branch !== null)?.branch ?? null;
  const command = `gh issue edit ${detail.number} --repo ${detail.repository} --add-label heph:ready`;
  return (
    <>
      <div className="lbl">What you can do</div>
      <ul className="steps">
        <li>
          Fix it by hand on the branch and push; the checks run again.{" "}
          {branch?.url != null && (
            <a href={branch.url} rel="noreferrer noopener">
              Open the branch ↗
            </a>
          )}{" "}
          {detail.pullRequest?.url != null && (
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
