import type { Run } from "../api";
import { ranWith, type RanRow, type RanSkill } from "../ranwith";
import { TableScroll } from "../TableScroll";

/**
 * What ran a ticket: the release of Athenaeum and the builds of Hephaestium at the top, and for
 * each step the skills it loaded, its lens, and the release and build it ran under. A value a run
 * was kept without reads unknown; it is never filled in from what is set today. When the release
 * or build changed while the ticket ran, the line says so and the steps that differ are marked.
 * What the system does not record at all, the persona and the time a build was made, is said so.
 */
export function RanPanel({ runs }: { readonly runs: readonly Run[] }) {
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
        <Cell name="heph control plane" value={ran.planeBuild} note="" />
        <Cell
          name="heph executor"
          value={ran.executorBuild}
          note={`${ran.workers.length === 0 ? "worker: not recorded" : `${ran.workers.length === 1 ? "worker" : "workers"}: ${ran.workers.join(", ")}`} · build time: not recorded`}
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

function Cell({ name, value, note, href = null }: { readonly name: string; readonly value: string | null; readonly note: string; readonly href?: string | null }) {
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
  return skill.url === null ? (
    <span className="sk">{inside}</span>
  ) : (
    <a className="sk" href={skill.url} rel="noreferrer noopener">
      {inside}
    </a>
  );
}

function Version({ value, differs }: { readonly value: string | null; readonly differs: boolean }) {
  if (value === null) return <td className="m small">unknown</td>;
  return (
    <td className={`m ${differs ? "diff" : "same"}`}>
      {value}
      {differs && <small>{" differs"}</small>}
    </td>
  );
}
