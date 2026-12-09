import type { Gate, Run } from "../api";
import { gateHistories, historyWords } from "../lenses";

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
export function GatesPanel({ runs, gates }: { readonly runs: readonly Run[]; readonly gates: ReadonlyMap<string, readonly Gate[]> }) {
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
