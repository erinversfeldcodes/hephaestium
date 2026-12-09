import { useEffect, useState } from "react";
import { AgentSaid } from "../AgentSaid";
import type { Client } from "../api";
import type { History, HistoryFinding, HistoryStep, StepBody } from "../history";
import { keyed } from "../keys";
import { runPath } from "../route";
import { ExternalLink } from "../ExternalLink";
import { Link } from "../Link";

/**
 * How a ticket went: every step in order along a rail, each a button that opens in place to what
 * happened in it. A step still going is marked, and the one not yet reached is a line of text
 * saying what comes next. An address that names a step, such as a bar's label in the Runs panel,
 * opens it.
 */
export function HowItWent({ client, history }: { readonly client: Client; readonly history: History }) {
  const [open, setOpen] = useState<ReadonlySet<string>>(
    () => new Set(history.steps.filter((step) => step.mark === "run").map((step) => step.key)),
  );

  useEffect(() => {
    const reveal = () => {
      const id = decodeURIComponent(window.location.hash.slice(1));
      const owner = id === "" ? undefined : document.getElementById(id)?.closest<HTMLElement>("[data-step]")?.dataset["step"];
      if (owner !== undefined) setOpen((now) => (now.has(owner) ? now : new Set(now).add(owner)));
    };
    reveal();
    window.addEventListener("hashchange", reveal);
    return () => window.removeEventListener("hashchange", reveal);
  }, []);

  function toggle(key: string) {
    setOpen((now) => {
      const next = new Set(now);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  }

  return (
    <section className="panel" id="history" aria-labelledby="history-heading">
      <h3 id="history-heading">How it went</h3>
      <p className="small">Each step opens to what happened in it. Runs, review rounds and revisions are all here, in order.</p>
      <ol className="tl" aria-label="Steps">
        {history.steps.map((step) => (
          <Step key={step.key} client={client} step={step} open={open.has(step.key)} toggle={() => toggle(step.key)} />
        ))}
        {history.next !== null && <li className="next small">{history.next}</li>}
      </ol>
    </section>
  );
}

function Step({
  client,
  step,
  open,
  toggle,
}: {
  readonly client: Client;
  readonly step: HistoryStep;
  readonly open: boolean;
  readonly toggle: () => void;
}) {
  return (
    <li id={step.key} data-step={step.key}>
      <span className="m" data-mark={step.mark} aria-hidden="true" />
      {step.runIds.slice(1).map((id) => (
        <span key={id} id={`step-${id}`} />
      ))}
      <button type="button" className="step-toggle" aria-expanded={open} aria-controls={`${step.key}-body`} onClick={toggle}>
        <b>{step.title}</b>
        {step.why !== null && <span className="why-tag">{step.why}</span>}
        {step.facts.length > 0 && <span className="small">{step.facts.join(" · ")}</span>}
        <span className="step-tg">{open ? "Hide" : "Show"}</span>
      </button>
      <div className="body" id={`${step.key}-body`} hidden={!open}>
        <Body client={client} body={step.body} />
      </div>
    </li>
  );
}

function Body({ client, body }: { readonly client: Client; readonly body: StepBody }) {
  switch (body.kind) {
    case "run":
      return (
        <div role="group" id={`run-${body.run.id}`} aria-label={`${body.run.kind} run ${body.run.id}`}>
          <p>{body.sentence}</p>
          {body.run.did !== null && <p className="did">{`What it did: ${body.run.did}`}</p>}
          {body.run.ticketText ? (
            <p className="small" title={body.run.ticketText}>
              {`ticket text ${body.run.ticketText.slice(0, 7)}`}
            </p>
          ) : null}
          <p className="links-line">
            <AgentSaid key={body.run.id} client={client} runId={body.run.id} />
            {body.commit !== null && (
              <ExternalLink href={body.commit.url}>{`Commit ${body.commit.sha.slice(0, 7)} ↗`}</ExternalLink>
            )}
            <Link to={runPath(body.run.id)}>Open the run</Link>
          </p>
        </div>
      );
    case "gate":
      return (
        <>
          {body.gate.output !== null && body.gate.output !== "" ? (
            <pre aria-label={`Output of ${body.gate.name}`}>{body.gate.output}</pre>
          ) : (
            <p className="small">The gate's output was not kept.</p>
          )}
          {body.gate.omittedLines > 0 && (
            <p className="small">{`${body.gate.omittedLines} earlier ${body.gate.omittedLines === 1 ? "line is" : "lines are"} left out.`}</p>
          )}
          {body.startsRevision && <p>Hephaestium started a revision because of this.</p>}
        </>
      );
    case "review":
      return (
        <>
          <p>{body.sentence}</p>
          {body.findings !== null &&
            (body.findings.length === 0 ? (
              <p className="small">Nothing was found in this round.</p>
            ) : (
              <ul className="fnd-list" aria-label="Findings of this round">
                {keyed(body.findings, (finding) => `${finding.lens} ${finding.title}`).map(([key, finding]) => (
                  <Finding key={key} finding={finding} />
                ))}
              </ul>
            ))}
          <p className="links-line">
            {body.lenses.map((lens) => (
              <Link key={lens.runId} to={runPath(lens.runId)}>{`${lens.lens}: ${lens.word}`}</Link>
            ))}
          </p>
        </>
      );
    case "checks":
    case "merged":
      return (
        <p>
          {body.sentence}{" "}
          <ExternalLink href={body.pullRequest.url}>{`Pull request #${body.pullRequest.number} ↗`}</ExternalLink>
        </p>
      );
  }
}

function Finding({ finding }: { readonly finding: HistoryFinding }) {
  const severity = finding.severity === null ? null : finding.severity.replace(/^./, (c) => c.toUpperCase());
  const rank = [severity, finding.blocking ? "blocks" : null].filter((word) => word !== null).join(" · ");
  return (
    <li className="fnd">
      <span className="sev">{rank === "" ? "No severity" : rank}</span>
      <span className="what">
        <b>{finding.title}</b>
      </span>
      <span className="st" data-status={finding.status.kind}>
        {finding.status.kind === "open" ? "Still open" : finding.status.revision === null ? "Fixed" : `Fixed in revision ${finding.status.revision}`}
      </span>
      <span className="meta">
        {[finding.lens, finding.place].filter((part) => part !== null).join(" · ")}
        {finding.commentUrl !== null && (
          <>
            {" · "}
            <a href={finding.commentUrl} rel="noreferrer noopener">
              Comment on the PR ↗
            </a>
          </>
        )}
      </span>
    </li>
  );
}
