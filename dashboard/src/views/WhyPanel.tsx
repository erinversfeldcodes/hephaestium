import { useState } from "react";
import type { AttemptDiff, Client, TicketTrace } from "../api";
import { when } from "../format";
import { categoryWords, causeWords, runsOf, workloadOf } from "../tracewords";
import { Shown, useRemote } from "../useRemote";

/**
 * Why a ticket is where it is, said from its trace: what a table of rules makes of the latest run
 * and the spans it rests on, what started each run, and what two attempts recorded differently. It
 * says what the control plane keeps no record of, so that a span that is missing is not read as
 * nothing having happened.
 */
export function WhyPanel({ client, repository, number }: { readonly client: Client; readonly repository: string; readonly number: number }) {
  const trace = useRemote(() => client.trace(repository, number), [client, repository, number]);

  return (
    <section className="panel" aria-labelledby="why-heading">
      <h3 id="why-heading">Why</h3>
      <Shown state={trace}>{(value) => <Reading client={client} repository={repository} number={number} trace={value} />}</Shown>
    </section>
  );
}

function Reading({ client, repository, number, trace }: { readonly client: Client; readonly repository: string; readonly number: number; readonly trace: TicketTrace }) {
  const runs = runsOf(trace);
  const { diagnosis } = trace;

  return (
    <>
      <p className="why-said">
        <strong>{categoryWords(diagnosis.category)}</strong> {diagnosis.said}
      </p>
      {diagnosis.cites.length > 0 && (
        <>
          <h4>It rests on</h4>
          <ul aria-label="The spans it rests on" className="why-cites">
            {diagnosis.cites.map((cite) => (
              <li key={cite.id}>
                {cite.name} <code>{cite.id}</code>
              </li>
            ))}
          </ul>
        </>
      )}
      {runs.length > 0 && (
        <>
          <h4>What started each run</h4>
          <ol aria-label="What started each run" className="why-runs">
            {runs.map((run) => (
              <li key={run.id}>
                <strong>{run.name}</strong> {when(run.start)}: {causeWords(run)}
              </li>
            ))}
          </ol>
        </>
      )}
      {runs.length >= 2 && <Compare client={client} repository={repository} number={number} runs={runs.map((run) => ({ id: workloadOf(run), label: `${run.name}, ${when(run.start)}`, kind: run.name }))} />}
      <details>
        <summary>What is not in the trace</summary>
        <ul>
          {trace.notRecorded.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      </details>
    </>
  );
}

interface Choice {
  readonly id: string;
  readonly label: string;
  readonly kind: string;
}

/** The two latest runs of the kind of the latest run, else the two latest runs. */
function firstTwo(runs: readonly Choice[]): readonly [string, string] {
  const latest = runs.at(-1)!;
  const same = runs.filter((run) => run.kind === latest.kind);
  const pair = same.length >= 2 ? same.slice(-2) : runs.slice(-2);
  return [pair[0]!.id, pair[1]!.id];
}

function Compare({ client, repository, number, runs }: { readonly client: Client; readonly repository: string; readonly number: number; readonly runs: readonly Choice[] }) {
  const [initial] = useState(() => firstTwo(runs));
  const [first, setFirst] = useState(initial[0]);
  const [second, setSecond] = useState(initial[1]);
  const [diff, setDiff] = useState<AttemptDiff | "waiting" | "failed" | null>(null);

  async function compare(): Promise<void> {
    setDiff("waiting");
    try {
      setDiff(await client.attemptDiff(repository, number, first, second));
    } catch {
      setDiff("failed");
    }
  }

  return (
    <>
      <h4>Why two attempts differed</h4>
      <div className="why-pick">
        <label>
          First attempt
          <select value={first} onChange={(event) => setFirst(event.target.value)}>
            {runs.map((run) => (
              <option key={run.id} value={run.id}>
                {run.label}
              </option>
            ))}
          </select>
        </label>
        <label>
          Second attempt
          <select value={second} onChange={(event) => setSecond(event.target.value)}>
            {runs.map((run) => (
              <option key={run.id} value={run.id}>
                {run.label}
              </option>
            ))}
          </select>
        </label>
        <button type="button" onClick={() => void compare()}>
          Compare
        </button>
      </div>
      <div aria-live="polite">
        {diff === "waiting" && <p>Reading the two runs.</p>}
        {diff === "failed" && <p>The two runs could not be read, so they are not compared.</p>}
        {diff !== null && diff !== "waiting" && diff !== "failed" && <Differences diff={diff} />}
      </div>
    </>
  );
}

function Differences({ diff }: { readonly diff: AttemptDiff }) {
  if (diff.differences.length === 0) return <p>Nothing that was recorded differs between them.</p>;
  const side = (lines: readonly string[]) => (lines.length === 0 ? "nothing recorded" : lines.join("; "));
  return (
    <>
      <ul aria-label="What differed" className="why-diff">
        {diff.differences.map((row) => (
          <li key={row.field}>
            <strong>{row.label}</strong>
            <dl>
              <dt>{`First (${diff.a.kind})`}</dt>
              <dd>{side(row.a)}</dd>
              <dt>{`Second (${diff.b.kind})`}</dt>
              <dd>{side(row.b)}</dd>
            </dl>
          </li>
        ))}
      </ul>
      {diff.same.length > 0 && <p className="small">{`The same in both: ${diff.same.map((row) => row.label).join(", ")}.`}</p>}
    </>
  );
}
