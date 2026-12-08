import { useState } from "react";
import type { AgentText, Client } from "./api";
import { Shown, useReloadable } from "./useRemote";

/** One run's words, which are read from the control plane only when a person asks. */
export function AgentSaid({ client, runId }: { readonly client: Client; readonly runId: string }) {
  // The run a person asked to read, so that the words of one run are never offered as another's.
  const [askedFor, setAskedFor] = useState<string | null>(null);
  // Not asked: nothing is read. What was read stays shown while it is read again, so that the control
  // that was pressed is still there with the keyboard's place on it.
  const asked = askedFor === runId;
  const [words, readAgain] = useReloadable<AgentText | null>(
    () => (asked ? client.agentText(runId) : Promise.resolve(null)),
    [client, runId, asked],
  );

  if (!asked) {
    return (
      <button type="button" onClick={() => setAskedFor(runId)}>
        Read what the agent said
      </button>
    );
  }
  return (
    <>
      {/* Between the press and the first read the state still holds the nothing that was read before it, which is waiting. */}
      <Shown state={words} failure="What the agent said could not be read.">
        {(said) => (said === null ? <p>Loading</p> : <Said text={said} />)}
      </Shown>
      {(words.kind === "failed" || (words.kind === "loaded" && words.value !== null)) && (
        <button type="button" onClick={readAgain}>
          Read again
        </button>
      )}
    </>
  );
}

function Said({ text }: { readonly text: AgentText }) {
  if (text.account === null && text.question === null && text.diagnosis === null && text.findings.length === 0) {
    return <p>The agent said nothing in this run.</p>;
  }
  return (
    <>
      {text.diagnosis !== null && (
        <>
          <h5>What stopped the run</h5>
          <pre className="agent-text">{text.diagnosis}</pre>
        </>
      )}
      {text.findings.length > 0 && (
        <>
          <h5>What it says of each finding</h5>
          <ul aria-label="What it says of each finding">
            {text.findings.map((account) => (
              <li key={account.finding}>
                <strong>{account.finding}</strong>
                <pre className="agent-text">
                  {account.cannot !== ""
                    ? `Cannot be met: ${account.cannot}`
                    : `Changed: ${account.changed}\nShown by: ${account.evidence}`}
                </pre>
              </li>
            ))}
          </ul>
        </>
      )}
      {text.question !== null && (
        <>
          <h5>The agent's question</h5>
          <pre className="agent-text">{text.question}</pre>
        </>
      )}
      {text.account !== null && (
        <>
          <h5>The agent's account</h5>
          <pre className="agent-text">{text.account}</pre>
        </>
      )}
    </>
  );
}
