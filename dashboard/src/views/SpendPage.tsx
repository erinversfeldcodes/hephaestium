import type { Client, SpendDay, TicketSummary } from "../api";
import { amount, amounts } from "../format";
import { RankedBars } from "../RankedBars";
import { TableScroll } from "../TableScroll";
import { Link } from "../Link";
import { spendPath } from "../route";
import { share } from "../spend";
import { byRepository, changeWords, columns, dayWords, headline, heightOf, WINDOW } from "../spendpage";
import { Tile } from "../Tile";
import { Shown, useRemote } from "../useRemote";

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

interface Everything {
  readonly tickets: readonly TicketSummary[];
  readonly spent: ReadonlyMap<string, readonly SpendDay[]>;
}

/**
 * What is spent across every repository at once. The API answers for one repository at a time, so
 * the repositories are those the tickets are in, each asked for twice the window, to compare the
 * last 14 days with the 14 before.
 */
function AllRepositories({ client, now }: { readonly client: Client; readonly now: number }) {
  const everything = useRemote<Everything>(async () => {
    const tickets = await client.tickets();
    const repositories = [...new Set(tickets.map((ticket) => ticket.repository))].sort();
    const entries = await Promise.all(repositories.map(async (name) => [name, await client.spendDays(name, 2 * WINDOW)] as const));
    return { tickets, spent: new Map(entries) };
  }, [client]);

  return (
    <Shown state={everything}>
      {({ tickets, spent }) => {
        if (spent.size === 0) return <p>No repository has had a run yet.</p>;
        const figures = headline(spent, tickets, now);
        const perDay = columns(spent, now);
        const perRepository = byRepository(spent, now);
        const tallest = Math.max(...perDay.map((c) => c.usd));
        const total = perDay.reduce((n, c) => n + c.usd, 0);
        return (
          <>
            <p className="sub">{`All repositories, last ${WINDOW} days.`}</p>
            <div className="tiles" style={{ marginTop: 0 }}>
              <Tile name={`Last ${WINDOW} days`} value={amount("usd", figures.last)} note={changeWords(figures.change)} />
              <Tile name="Today" value={amount("usd", figures.today)} note="spent so far, UTC" />
              <Tile
                name="Per merged ticket"
                value={figures.perTicket === null ? "none" : amount("usd", figures.perTicket)}
                note={figures.merged === 0 ? `none merged in ${WINDOW} days` : `median of ${figures.merged}`}
              />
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
