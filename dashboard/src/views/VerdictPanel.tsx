import type { OwedItem, Requirement, RequirementChange, Verdict } from "../api";
import { ago, unsnake, when } from "../format";
import { keyed } from "../keys";
import { counts, currentTag, deltaWords, earlierTag, evidenceWords, isMet, isNotChecked, metWords, outOfReachWords, sinceThen, statusWords, triggerWords } from "../verdict";

/** What names a requirement among the others of its verdict: its words, which a verdict that lacks them says so of. */
const requirementName = (requirement: Requirement): string => requirement.text ?? "";

/**
 * The verdict of a ticket, calmly: a summary, one row for each requirement in the order they
 * were written, and the one that is not met opened to say what was missing and what the judge
 * looked at. Earlier verdicts are folded under one line, each opening to its own rows and to what
 * changed since.
 */
export function VerdictPanel({ verdicts, now }: { readonly verdicts: readonly Verdict[]; readonly now: number }) {
  const latest = verdicts.at(-1);
  const earlier = verdicts.slice(0, -1).reverse();

  return (
    <section className="panel" id="verdict" aria-labelledby="verdicts-heading">
      <div className="vhead">
        <h3 id="verdicts-heading">Verdict</h3>
        {latest !== undefined && <span className="small">{judged(latest, now)}</span>}
      </div>
      {latest === undefined ? (
        <p>No verdict has been given for this ticket. A ticket is judged after its pull request merges.</p>
      ) : (
        <>
          <Summary verdict={latest} />
          <div className="rows">
            {keyed(latest.requirements, requirementName).map(([key, requirement], index) => (
              <Row
                key={key}
                address={`req-${index + 1}`}
                requirement={requirement}
                tag={currentTag(latest.changes?.find((c) => c.text === requirement.text)?.change)}
              />
            ))}
          </div>
          <Owed items={latest.owed} />
          {earlier.length > 0 && (
            <details className="earlier">
              <summary>{`Earlier verdicts (${earlier.length})`}</summary>
              {earlier.map((verdict) => (
                <Past key={verdict.workload} verdict={verdict} latest={latest} />
              ))}
            </details>
          )}
        </>
      )}
    </section>
  );
}

function judged(verdict: Verdict, now: number): string {
  const when_ = verdict.at === null ? "Judged at an unknown time" : `Judged ${ago(Date.parse(verdict.at), now)}`;
  const why = triggerWords(verdict.trigger);
  return why === null ? when_ : `${when_}, ${why}`;
}

/** One segment for each requirement, and the count in words: the colours say nothing the words do not. */
function Bar({ verdict }: { readonly verdict: Verdict }) {
  return (
    <span className="seg" aria-hidden="true">
      {keyed(verdict.requirements, requirementName).map(([key, requirement]) => (
        <i key={key} data-met={isMet(requirement)} />
      ))}
    </span>
  );
}

function Summary({ verdict }: { readonly verdict: Verdict }) {
  const { notChecked } = counts(verdict);
  const outOfReach = outOfReachWords(verdict);
  return (
    <>
      <div className="vsum">
        <Bar verdict={verdict} />
        <span>{notChecked === 0 ? <Tally verdict={verdict} /> : <b>{metWords(verdict)}</b>}</span>
      </div>
      {verdict.verdict === "cannot_judge" && <p className="small">Could not be judged: a requirement the judge could not check is not counted as not met.</p>}
      {outOfReach !== null && <p className="small">{outOfReach}</p>}
      {verdict.writtenVerdict !== null && verdict.writtenVerdict !== verdict.verdict && (
        <p className="small">{`The judge wrote ${unsnake(verdict.writtenVerdict)}; it is read as ${verdict.verdict === "cannot_judge" ? "could not be judged" : unsnake(verdict.verdict)}.`}</p>
      )}
    </>
  );
}

/** "3 of 4 requirements met", with the figure in bold. */
function Tally({ verdict }: { readonly verdict: Verdict }) {
  const { met, total } = counts(verdict);
  return (
    <>
      <b>{`${met} of ${total}`}</b> {total === 1 ? "requirement" : "requirements"} met
    </>
  );
}

function Row({
  address,
  requirement,
  tag,
}: {
  /** The requirement's address on the page, for the latest verdict only: an earlier one repeats it. */
  readonly address?: string;
  readonly requirement: Requirement;
  readonly tag: string | null;
}) {
  const met = isMet(requirement);
  const evidence = evidenceWords(requirement);
  return (
    <div className="vrow" id={address} data-met={met}>
      <span className="mark" role="img" aria-label={met ? "met" : statusWords(requirement)}>
        {met ? "✓" : isNotChecked(requirement) ? "?" : "✕"}
      </span>
      <span className="req">{requirement.text ?? "A requirement with no text"}</span>
      <span className="ev">
        {/* The edge says what the judge found, never the status: the mark names that. */}
        {met ? (
          <>
            {tag !== null && <b>{`${tag} · `}</b>}
            {evidence}
          </>
        ) : (
          <>
            {evidence}
            {tag !== null && <b>{` · ${tag}`}</b>}
          </>
        )}
      </span>
      {!met && <Open requirement={requirement} evidence={evidence} />}
    </div>
  );
}

/** What a requirement that is not met is missing, what the judge looked at, and what it waits on. */
function Open({ requirement, evidence }: { readonly requirement: Requirement; readonly evidence: string }) {
  const waits = requirement.status === "owed" || requirement.status === "cannot_judge";
  return (
    <dl>
      {requirement.gap !== null && (
        <>
          <dt>{waits ? "Next" : "Missing"}</dt>
          <dd>{requirement.gap}</dd>
        </>
      )}
      {waits && requirement.settledBy !== null && (
        <>
          <dt>Waits on</dt>
          <dd>{unsnake(requirement.settledBy)}</dd>
        </>
      )}
      <dt>Looked at</dt>
      <dd>{evidence}</dd>
    </dl>
  );
}

/** What the verdict says is owed, under the requirements it explains: when each can be run, by what command, what settles it, and who does what when it needs a person. */
function Owed({ items }: { readonly items: readonly OwedItem[] }) {
  if (items.length === 0) return null;
  return (
    <ul className="owed" aria-label="What is owed">
      {keyed(items, (item) => item.what).map(([key, item]) => (
        <li key={key}>
          <b>{item.what}</b>
          <dl>
            {item.when !== null && (
              <>
                <dt>When</dt>
                <dd>{item.when}</dd>
              </>
            )}
            {item.run !== null && (
              <>
                <dt>Run</dt>
                <dd>
                  <code>{item.run}</code>
                </dd>
              </>
            )}
            {item.settledBy !== null && (
              <>
                <dt>Settled by</dt>
                <dd>{item.settledBy}</dd>
              </>
            )}
            {item.arrival === "needs_action" && (
              <>
                <dt>Needs action</dt>
                <dd>{[item.actionDo, item.actionWho === null ? null : `by ${item.actionWho}`].filter((part) => part !== null).join(", ") || "not said what"}</dd>
              </>
            )}
            {item.arrival === "arrives" && (
              <>
                <dt>Arrival</dt>
                <dd>Arrives of itself</dd>
              </>
            )}
          </dl>
        </li>
      ))}
    </ul>
  );
}

function Past({ verdict, latest }: { readonly verdict: Verdict; readonly latest: Verdict }) {
  const changes = new Map<string, RequirementChange>(sinceThen(verdict, latest).map((c) => [c.text, c.change]));
  const why = triggerWords(verdict.trigger);
  return (
    <details className="past">
      <summary>
        <span className="when">{when(verdict.at)}</span>
        {why !== null && <span className="trig">{why}</span>}
        <span>
          {counts(verdict).notChecked === 0 ? (
            <>
              <b>{`${counts(verdict).met} of ${counts(verdict).total}`}</b> met
            </>
          ) : (
            <b>{metWords(verdict)}</b>
          )}
        </span>
        <Bar verdict={verdict} />
      </summary>
      <p className="delta">{deltaWords(verdict, latest)}</p>
      <div className="rows">
        {keyed(verdict.requirements, requirementName).map(([key, requirement]) => (
          <Row key={key} requirement={requirement} tag={earlierTag(requirement.text === null ? undefined : changes.get(requirement.text))} />
        ))}
      </div>
      <Owed items={verdict.owed} />
    </details>
  );
}
