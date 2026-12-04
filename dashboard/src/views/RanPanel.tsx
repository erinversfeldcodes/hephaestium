import type { Run } from "../api";
import { ago } from "../format";
import { ranWith, type RanRow, type RanSkill } from "../ranwith";
import { TableScroll } from "../TableScroll";

/**
 * What ran a ticket: the release of Athenaeum and the builds of Hephaestium at the top, and for
 * each step the skills it loaded, its lens, and the release and build it ran under. A value a run
 * was kept without reads unknown; it is never filled in from what is set today. When the release
 * or build changed while the ticket ran, the line says so and the steps that differ are marked.
 * What the system does not record at all, the persona, is said so; so is a commit whose time was not kept.
 */
export function RanPanel({ runs, now = Date.now() }: { readonly runs: readonly Run[]; readonly now?: number }) {
  const ran = ranWith(runs);
  return (
    <section className="panel" id="harness" aria-labelledby="harness-heading">
      <h3 id="harness-heading">What ran it</h3>
      <p className="small" style={{ margin: 0 }}>
        {ran.line}
      </p>
      <div className="vers">
        <Cell
          name="Athenaeum"
          value={ran.release}
          href={ran.releaseUrl}
          note={ran.moved && ran.release !== null ? "the latest of more than one" : ""}
        />
        <Cell name="heph control plane" value={ran.planeBuild} note="" built={built(ran.planeBuild, ran.planeBuildTime, now)} />
        <Cell
          name="heph executor"
          value={ran.executorBuild}
          note={ran.workers.length === 0 ? "worker: not recorded" : `${ran.workers.length === 1 ? "worker" : "workers"}: ${ran.workers.join(", ")}`}
          built={built(ran.executorBuild, ran.executorBuildTime, now)}
        />
        <Cell name="Persona" value="not recorded" note="the system has no persona to record" />
      </div>
      <TableScroll>
        <table className="ran" aria-label="What ran each step">
          <thead>
            <tr>
              <th>Step</th>
              <th>Worker</th>
              <th>Skills and lens</th>
              <th>Athenaeum</th>
              <th>heph build</th>
            </tr>
          </thead>
          <tbody>
            {ran.rows.map((row) => (
              <tr key={row.id}>
                <td>{row.label}</td>
                <td className={row.worker === null ? "small" : undefined}>{row.worker ?? "not recorded"}</td>
                <td>
                  <Skills row={row} />
                </td>
                <Version value={row.release} differs={row.releaseDiffers} />
                <Version value={row.build} differs={row.buildDiffers} />
              </tr>
            ))}
          </tbody>
        </table>
      </TableScroll>
    </section>
  );
}

/** When the commit a build was made from was made, for a build that is known: how long ago, with the exact time to hover. */
function built(build: string | null, time: string | null, now: number): { readonly words: string; readonly exact: string | null } | null {
  if (build === null) return null;
  if (time === null || Number.isNaN(Date.parse(time))) return { words: "commit time: not recorded", exact: null };
  return { words: `built from a commit made ${ago(Date.parse(time), now)}`, exact: time };
}

function Cell({
  name,
  value,
  note,
  href = null,
  built = null,
}: {
  readonly name: string;
  readonly value: string | null;
  readonly note: string;
  readonly href?: string | null;
  readonly built?: { readonly words: string; readonly exact: string | null } | null;
}) {
  return (
    <div>
      <div className="k">{name}</div>
      <div className="v">
        {value !== null && href !== null ? (
          <a href={href} rel="noreferrer noopener">
            {`${value} ↗`}
          </a>
        ) : (
          (value ?? "unknown")
        )}
      </div>
      {note !== "" && <div className="d">{note}</div>}
      {built !== null && (
        <div className="d" title={built.exact ?? undefined}>
          {built.words}
        </div>
      )}
    </div>
  );
}

function Skills({ row }: { readonly row: RanRow }) {
  if (row.skills === null) return <span className="small">unknown</span>;
  return (
    <>
      {row.skills.length === 0 ? <span className="small">none recorded</span> : row.skills.map((skill) => <Skill key={skill.name} skill={skill} />)}
      {row.lens !== null && <span className="small">{` lens ${row.lens}`}</span>}
    </>
  );
}

/** A skill as a chip: its name, the short hash of its text and how the agent came to have it, linking to its text where that is known. */
function Skill({ skill }: { readonly skill: RanSkill }) {
  const known = [skill.hash, skill.use].filter((part) => part !== null).join(" · ");
  const inside = (
    <>
      {skill.name}
      {known !== "" && <small>{` ${known}`}</small>}
    </>
  );
  const chip =
    skill.url === null ? (
      <span className="sk">{inside}</span>
    ) : (
      <a className="sk" href={skill.url} rel="noreferrer noopener">
        {inside}
      </a>
    );
  return (
    <>
      {chip}
      {skill.judgement !== null && (
        <span className="small">{` A model judged it ${verdictWords[skill.judgement.verdict]}${skill.judgement.evidence === null ? "" : `: \u201c${skill.judgement.evidence}\u201d`}. `}</span>
      )}
    </>
  );
}

/** What each verdict of the judge is called; the judge reads a summary of the run, so its word is a reading to check, not a fact. */
const verdictWords = { followed: "followed", not_followed: "not followed", unknown: "neither way" } as const;

function Version({ value, differs }: { readonly value: string | null; readonly differs: boolean }) {
  if (value === null) return <td className="m small">unknown</td>;
  return (
    <td className={`m ${differs ? "diff" : "same"}`}>
      {value}
      {differs && <small>{" differs"}</small>}
    </td>
  );
}
