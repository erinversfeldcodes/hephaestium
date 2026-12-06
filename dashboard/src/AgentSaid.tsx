import { useRef, useState } from "react";
import type { AgentText, Client } from "./api";

type Words =
  | { readonly kind: "closed" }
  | { readonly kind: "loading" }
  | { readonly kind: "failed" }
  | { readonly kind: "read"; readonly text: AgentText };

/** One run's words, which are read from the control plane only when a person asks. */
export function AgentSaid({ client, runId }: { readonly client: Client; readonly runId: string }) {
  const [words, setWords] = useState<Words>({ kind: "closed" });

  const reading = useRef(false);

  // What was read stays shown while it is read again, so that the control that was pressed is
  // still there with the keyboard's place on it.
  function read() {
    if (reading.current) return;
    reading.current = true;
    if (words.kind === "closed") setWords({ kind: "loading" });
    client.agentText(runId).then(
      (text) => setWords({ kind: "read", text }),
      () => setWords({ kind: "failed" }),
    ).finally(() => {
      reading.current = false;
    });
  }

  return (
    <>
      {words.kind === "closed" && (
        <button type="button" onClick={read}>
          Read what the agent said
        </button>
      )}
      {words.kind === "loading" && <p>Loading</p>}
      {words.kind === "failed" && <p role="alert">What the agent said could not be read.</p>}
      {words.kind === "read" && <Said text={words.text} />}
      {(words.kind === "read" || words.kind === "failed") && (
        <button type="button" onClick={read}>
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
