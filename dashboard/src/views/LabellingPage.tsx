import { useEffect, useRef, useState } from "react";
import type { Agreement, Call, Calibration, Client, JudgeCalibration, LabelItem } from "../api";
import { percent } from "../format";
import { Link } from "../Link";
import { labellingPath, ticketPath } from "../route";
import { TableScroll } from "../TableScroll";
import { Shown, useReloadable } from "../useRemote";

/** What each kind is asked, and what each of the two calls is called for it. */
const asks: Readonly<Record<LabelItem["kind"], { readonly question: string; readonly pass: string; readonly fail: string; readonly said: (item: LabelItem) => string }>> = {
  finding: {
    question: "Is this finding right?",
    pass: "Wrong, it is not a problem",
    fail: "Right, it is a problem",
    said: (item) => `The ${item.judge} lens raised this finding.`,
  },
  requirement_verdict: {
    question: "Is this requirement met?",
    pass: "Met",
    fail: "Not met",
    said: (item) => `The completeness judge says it is ${item.judgeCall === "pass" ? "met" : "not met"}.`,
  },
  action_judged: {
    question: "Did this call serve the ticket?",
    pass: "It served the ticket",
    fail: "It was a side effect",
    said: (item) => `The judge of ${item.judge} says it ${item.judgeCall === "pass" ? "served the ticket" : "was a side effect"}.`,
  },
  lens_approval: {
    question: "Should this change have passed the lens?",
    pass: "It should have passed",
    fail: "It should not have passed",
    said: (item) => `The ${item.judge} lens approved this change.`,
  },
  skill_followed: {
    question: "Was the skill followed?",
    pass: "Followed",
    fail: "Not followed",
    said: (item) => `The judge of ${item.judge} says it was ${item.judgeCall === "pass" ? "followed" : "not followed"}.`,
  },
};

const shareWords = (share: number | null) => (share === null ? "none" : percent(share));

/**
 * What a person labels, one thing at a time, and how far each model judge agrees with what they
 * have labelled. A labelled thing is not offered again, so the next is always one nobody has said
 * anything of.
 */
export function LabellingPage({ client, repository }: { readonly client: Client; readonly repository: string | null }) {
  const [queue, reloadQueue] = useReloadable(() => client.labelQueue(repository), [client, repository]);
  const [calibration, reloadCalibration] = useReloadable(() => client.calibration(repository), [client, repository]);
  const [said, setSaid] = useState<string | null>(null);
  // The thing a label was sent for is the queue as it was read then. The buttons stay off until a
  // newer read replaces it: the card that was labelled is shown until then, and a second press
  // would label it again over the first call. Being off by what is shown, and not by a flag set
  // later, means the next card's buttons are on in the same render that shows it, so the keyboard
  // can be handed to one.
  const [sentFor, setSentFor] = useState<unknown>(null);
  const sent = useRef<unknown>(null);
  const sending = sentFor === queue;
  const card = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  // After a label the next thing is read, and the keyboard's place is handed to it: the decision
  // that was pressed is gone with the thing it was for.
  const handOver = useRef(false);

  useEffect(() => {
    if (!handOver.current || queue.kind !== "loaded") return;
    handOver.current = false;
    (card.current?.querySelector<HTMLButtonElement>("button") ?? heading.current)?.focus();
  }, [queue]);

  async function decide(item: LabelItem, call: Call): Promise<void> {
    if (sent.current === queue) return;
    sent.current = queue;
    setSentFor(queue);
    const answer = await client.label(item.kind, item.id, call);
    if (answer.ok) {
      setSaid("Labelled.");
      handOver.current = true;
      reloadQueue();
      reloadCalibration();
    } else {
      sent.current = null;
      setSentFor(null);
      setSaid(`Not labelled: ${answer.error}`);
    }
  }

  return (
    <section aria-labelledby="labelling-heading">
      <h2 id="labelling-heading">Labelling</h2>
      <p>{repository === null ? "All repositories." : repository} {repository !== null && <Link to={labellingPath(null)}>All repositories</Link>}</p>
      <p role="status">{said}</p>
      <Shown state={queue}>
        {(next) => (
          <>
            <p>
              {next.labelled} labelled, {next.remaining} left to label.
            </p>
            {next.item === null ? (
              <>
                <h3 tabIndex={-1} ref={heading}>Nothing left to label</h3>
                <p>Every thing a judge has said that can be checked has a label.</p>
              </>
            ) : (
              <div ref={card} className="label-card">
                <h3 tabIndex={-1} ref={heading}>{asks[next.item.kind].question}</h3>
                <p>{asks[next.item.kind].said(next.item)}</p>
                <blockquote>{next.item.summary}</blockquote>
                <dl>
                  {next.item.details.map((detail) => (
                    <div key={detail.label}>
                      <dt>{detail.label}</dt>
                      <dd>{detail.text}</dd>
                    </div>
                  ))}
                </dl>
                <p>
                  <Link to={ticketPath(next.item.repository, next.item.ticket)}>
                    {next.item.repository}#{next.item.ticket}
                  </Link>
                </p>
                {(next.item.model !== null || next.item.version !== null) && (
                  <p className="label-meta">
                    {next.item.model ?? "model unknown"}, release {next.item.version ?? "unknown"}
                  </p>
                )}
                <p className="label-calls">
                  <button type="button" disabled={sending} onClick={() => void decide(next.item!, "fail")}>
                    {asks[next.item.kind].fail}
                  </button>{" "}
                  <button type="button" disabled={sending} onClick={() => void decide(next.item!, "pass")}>
                    {asks[next.item.kind].pass}
                  </button>
                </p>
              </div>
            )}
          </>
        )}
      </Shown>
      <h3>How the judges agree with you</h3>
      <Shown state={calibration}>{(figures) => <CalibrationTable figures={figures} />}</Shown>
    </section>
  );
}

function standing(row: Agreement, figures: Calibration): string {
  if (row.belowThreshold) return `Below ${shareWords(figures.minAgreement)}: cannot block or approve alone where the repository holds judges to it`;
  if (!row.enough) return `Needs ${figures.minSample - row.n} more labels`;
  return "Within its threshold";
}

function CalibrationTable({ figures }: { readonly figures: Calibration }) {
  if (figures.judges.length === 0) return <p>No judge has been labelled yet.</p>;
  return (
    <TableScroll>
      <table>
        <caption>Each figure is a share of the labels, and the labels are counted beside it.</caption>
        <thead>
          <tr>
            <th scope="col">Judge</th>
            <th scope="col">Labels</th>
            <th scope="col">Agreement</th>
            <th scope="col">False pass</th>
            <th scope="col">False fail</th>
            <th scope="col">Judged again differently</th>
            <th scope="col">Standing</th>
          </tr>
        </thead>
        <tbody>
          {figures.judges.map((judge) => (
            <JudgeRows key={judge.judge} judge={judge} figures={figures} />
          ))}
        </tbody>
      </table>
    </TableScroll>
  );
}

function JudgeRows({ judge, figures }: { readonly judge: JudgeCalibration; readonly figures: Calibration }) {
  const deliberate = judge.flip.deliberate === 0 ? "none on purpose" : `${judge.flip.deliberate} on purpose`;
  const flip = judge.flip.rate === null ? "no input judged twice" : `${shareWords(judge.flip.rate)} of ${judge.flip.inputs} (${deliberate})`;
  return (
    <>
      <tr>
        <th scope="row">{judge.judge}</th>
        <td>{judge.n}</td>
        <td>{shareWords(judge.agreement)}</td>
        <td>{shareWords(judge.falsePass)}</td>
        <td>{shareWords(judge.falseFail)}</td>
        <td>{flip}</td>
        <td>{standing(judge, figures)}</td>
      </tr>
      {judge.byVersion.map((row) => (
        <tr key={`${row.model}|${row.version}`}>
          <th scope="row">
            {judge.judge}: {row.model ?? "model unknown"}, release {row.version ?? "unknown"}
          </th>
          <td>{row.n}</td>
          <td>{shareWords(row.agreement)}</td>
          <td>{shareWords(row.falsePass)}</td>
          <td>{shareWords(row.falseFail)}</td>
          <td />
          <td>{standing(row, figures)}</td>
        </tr>
      ))}
    </>
  );
}
