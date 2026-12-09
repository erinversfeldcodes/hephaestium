import type { ReviewEffort, Run } from "../api";
import { lensRows, lensWords } from "../lenses";
import { TableScroll } from "../TableScroll";

/**
 * What each lens found on the ticket, as a bar of what a revision fixed and what is left, with the
 * words beside it: a lens still reading says so, and one that found nothing says none. The table
 * behind holds the same numbers.
 */
export function LensBars({ effort, runs }: { readonly effort: ReviewEffort; readonly runs: readonly Run[] }) {
  const rows = lensRows(effort, runs);
  return (
    <section className="panel" id="lenses" aria-labelledby="lenses-heading">
      <h3 id="lenses-heading">Findings by lens</h3>
      {rows.length === 0 ? (
        <p>No lens has read this ticket yet.</p>
      ) : (
        <>
          <ul className="lens-bars" aria-label="Findings by lens, fixed and left">
            {rows.map((row) => (
              <li key={row.lens} data-state={row.state}>
                <span>{row.lens}</span>
                <span className="bar-small" aria-hidden="true">
                  <b data-part="fixed" style={{ width: `${row.found === 0 ? 0 : (row.fixed / row.found) * 100}%` }} />
                  <b data-part="left" style={{ width: `${row.found === 0 ? 0 : (row.left / row.found) * 100}%` }} />
                </span>
                <span className="small">{lensWords(row)}</span>
              </li>
            ))}
          </ul>
          <details className="tbl">
            <summary>Show as a table</summary>
            <TableScroll>
              <table aria-label="Findings by lens">
                <thead>
                  <tr>
                    <th>Lens</th>
                    <th className="n">Found</th>
                    <th className="n">Fixed</th>
                    <th className="n">Left</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row) => (
                    <tr key={row.lens}>
                      <td>{row.lens}</td>
                      <td className="n">{row.found}</td>
                      <td className="n">{row.fixed}</td>
                      <td className="n">{row.left}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </TableScroll>
          </details>
        </>
      )}
    </section>
  );
}
