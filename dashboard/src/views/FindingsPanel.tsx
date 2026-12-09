import { useState } from "react";
import type { Client, Finding, FindingOutcome } from "../api";
import { assertNever } from "../never";
import { when } from "../format";
import { Shown, useReloadable } from "../useRemote";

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
export function FindingsPanel({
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
