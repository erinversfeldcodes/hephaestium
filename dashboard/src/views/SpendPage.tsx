import type { Client, MergedTickets } from "../api";
import { amount, amounts } from "../format";
import { RankedBars } from "../RankedBars";
import { TableScroll } from "../TableScroll";
import { Link } from "../Link";
import { spendPath } from "../route";
import { share } from "../spend";
import { byRepository, changeWords, columns, dayWords, headline, heightOf, reviewShare, WINDOW } from "../spendpage";
import { Tile } from "../Tile";
import { Shown, useRemote, type Remote } from "../useRemote";

export function SpendPage({
  client,
  repository,
  now = Date.now(),
}: {
  readonly client: Client;
  readonly repository: string | null;
  /** The time that decides which day is today. */
  readonly now?: number;
}) {
  return (
    <section aria-labelledby="spend-page-heading">
      <h2 id="spend-page-heading">Spend</h2>
      {repository === null ? <AllRepositories client={client} now={now} /> : <Days client={client} repository={repository} />}
    </section>
  );
}

/**
 * What is spent across every repository at once, from one answer for twice the window, to compare
 * the last 14 days with the 14 before. What a merged ticket spent is the overview's own figure.
 */
function AllRepositories({ client, now }: { readonly client: Client; readonly now: number }) {
  const everything = useRemote(() => client.spendOverview(2 * WINDOW), [client]);
  const merged = useRemote(() => client.mergedTickets(WINDOW), [client]);

  return (
    <Shown state={everything}>
      {(overview) => {
        if (overview.days.length === 0) return <p>{`Nothing was spent in any repository in the last ${2 * WINDOW} days.`}</p>;
        const figures = headline(overview.days, now);
        const reviews = reviewShare(overview.days, now);
        const perDay = columns(overview.days, now);
        const perRepository = byRepository(overview.days, now);
        const tallest = Math.max(...perDay.map((c) => c.usd));
        const total = perDay.reduce((n, c) => n + c.usd, 0);
        return (
          <>
            <p className="sub">{`All repositories, last ${WINDOW} days.`}</p>
            <div className="tiles" style={{ marginTop: 0 }}>
              <Tile name={`Last ${WINDOW} days`} value={amount("usd", figures.last)} note={changeWords(figures.change)} />
              <Tile name="Today" value={amount("usd", figures.today)} note="spent so far, UTC" />
              <PerMergedTicket state={merged} />
              <Tile
                name="Reviews"
                value={reviews === null ? "-" : `${Math.round(reviews * 100)}%`}
                note={reviews === null ? `nothing was spent in the last ${WINDOW} days` : `of the last ${WINDOW} days' spend`}
              />
              <Tile name="Runs finished today" value={String(figures.finishedToday)} note="UTC date" />
            </div>

            <section className="panel" aria-labelledby="per-day-heading">
              <h3 id="per-day-heading">Per day</h3>
              <ol className="cols" aria-label={`Spend per day, last ${WINDOW} days`}>
                {perDay.map((column) => {
                  const words = `${column.today ? "Today, " : ""}${dayWords(column.day)}: ${amount("usd", column.usd)}`;
                  return (
                    <li key={column.day} className={column.today ? "col today" : "col"} tabIndex={0} aria-label={words} style={{ height: `${heightOf(column.usd, tallest)}%` }}>
                      <span className="tip" aria-hidden="true">
                        {words}
                      </span>
                    </li>
                  );
                })}
              </ol>
              <div className="xlab" aria-hidden="true">
                {perDay.map((column, index) => (
                  <span key={column.day} className={column.today ? "today" : undefined}>
                    {(perDay.length - 1 - index) % 2 === 0 ? Number(column.day.slice(8)) : ""}
                  </span>
                ))}
              </div>
              <details className="tbl">
                <summary>Show as a table</summary>
                <TableScroll>
                  <table aria-label="Spend per day">
                    <thead>
                      <tr>
                        <th>Day</th>
                        <th className="n">Spent</th>
                      </tr>
                    </thead>
                    <tbody>
                      {[...perDay].reverse().map((column) => (
                        <tr key={column.day}>
                          <td>{column.day}</td>
                          <td className="n">{amount("usd", column.usd)}</td>
                        </tr>
                      ))}
                      <tr>
                        <th scope="row">Total</th>
                        <th className="n">{amount("usd", total)}</th>
                      </tr>
                    </tbody>
                  </table>
                </TableScroll>
              </details>
            </section>

            <section className="panel" aria-labelledby="by-repository-heading">
              <h3 id="by-repository-heading">By repository</h3>
              <RankedBars
                label="Spend by repository"
                bars={perRepository.map((row) => ({
                  key: row.repository,
                  label: <Link to={spendPath(row.repository)}>{row.repository}</Link>,
                  width: share(row.usd, perRepository[0]?.usd ?? 0),
                  value: amount("usd", row.usd),
                }))}
              />
              <details className="tbl">
                <summary>Show as a table</summary>
                <TableScroll>
                  <table aria-label="Spend by repository">
                    <thead>
                      <tr>
                        <th>Repository</th>
                        <th className="n">Spent</th>
                      </tr>
                    </thead>
                    <tbody>
                      {perRepository.map((row) => (
                        <tr key={row.repository}>
                          <td>
                            <Link to={spendPath(row.repository)}>{row.repository}</Link>
                          </td>
                          <td className="n">{amount("usd", row.usd)}</td>
                        </tr>
                      ))}
                      <tr>
                        <th scope="row">Total</th>
                        <th className="n">{amount("usd", perRepository.reduce((n, row) => n + row.usd, 0))}</th>
                      </tr>
                    </tbody>
                  </table>
                </TableScroll>
              </details>
            </section>
          </>
        );
      }}
    </Shown>
  );
}

function Days({ client, repository }: { readonly client: Client; readonly repository: string }) {
  const days = useRemote(() => client.spendDays(repository, WINDOW), [client, repository]);

  return (
    <Shown state={days}>
      {(rows) =>
        rows.length === 0 ? (
          <p>{`Nothing was spent in the last ${WINDOW} days.`}</p>
        ) : (
          <>
            <p className="sub">{`${repository}, the last ${WINDOW} days.`}</p>
            <p>
              <Link to={spendPath(null)}>All repositories</Link>
            </p>
            <TableScroll>
              <table>
                <thead>
                  <tr>
                    <th>Day</th>
                    <th>Spent</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row) => (
                    <tr key={row.day}>
                      <td>{row.day}</td>
                      <td>{amounts(row.totals)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </TableScroll>
          </>
        )
      }
    </Shown>
  );
}

/** What a ticket that merged spent, the median of those whose spend the ledger holds; a failed read says it was not read and leaves the rest of the page as it is. */
function PerMergedTicket({ state }: { readonly state: Remote<MergedTickets> }) {
  if (state.kind === "loading") return <Tile name="Per merged ticket" value="-" note="reading" />;
  if (state.kind === "failed") return <Tile name="Per merged ticket" value="not read" note="the control plane did not say" />;
  const { merged, known, usd } = state.value;
  if (merged === 0) return <Tile name="Per merged ticket" value="none" note={`none merged in ${WINDOW} days`} />;
  if (usd === null) return <Tile name="Per merged ticket" value="not known" note={`${merged} merged, none with a spend`} />;
  const unknown = merged - known;
  return <Tile name="Per merged ticket" value={amount("usd", usd.median)} note={unknown === 0 ? `median of ${known}` : `median of ${known}, ${unknown} of ${merged} merged not known`} />;
}
