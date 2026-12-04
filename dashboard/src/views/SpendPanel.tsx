import type { TicketDetail } from "../api";
import { amount, amounts } from "../format";
import { RankedBars } from "../RankedBars";
import { TableScroll } from "../TableScroll";
import { compactTokens, ranked, share, spendLines, tokensByKind, totalOf } from "../spend";

/**
 * Where a ticket's spend went: dollars by step and tokens by kind, each as ranked bars with a
 * table behind them that holds the same numbers and a total row. Dollars are not split by kind of
 * token, because the ledger does not hold them that way, and nothing here pretends it does.
 */
export function SpendPanel({ detail, stepOf }: { readonly detail: TicketDetail; readonly stepOf: (runId: string) => string | null }) {
  const lines = spendLines(detail.workloads);
  const total = totalOf(lines);
  const byDollars = ranked(lines, "usd");
  const kinds = tokensByKind(detail.workloads);
  const kindTotal = kinds.reduce((n, k) => n + k.tokens, 0);

  return (
    <section className="panel" id="spend-panel" aria-labelledby="spend-heading">
      <h3 id="spend-heading">Where the spend went</h3>
      {lines.length === 0 ? (
        <p>Nothing has been spent on this ticket.</p>
      ) : (
        <>
          <p className="small">
            {`${amounts(detail.spend.totals)} over ${lines.length} ${lines.length === 1 ? "step" : "steps"}. Each step is a line in the ledger; tokens and dollars are kept apart, so a step with more tokens can cost less. Dollars are not split by kind of token.`}
          </p>
          <div className="two">
            <div>
              <div className="small">Dollars by step</div>
              <RankedBars
                label="Dollars by step"
                bars={byDollars.map((line) => ({
                  key: line.id,
                  label: stepOf(line.id) === null ? line.label : <a href={`#${stepOf(line.id)}`}>{line.label}</a>,
                  width: share(line.usd, byDollars[0]?.usd ?? 0),
                  value: (
                    <>
                      {amount("usd", line.usd)} <span>{compactTokens(line.tokens)}</span>
                      {line.running && <span>{" so far"}</span>}
                    </>
                  ),
                }))}
              />
            </div>
            <div>
              <div className="small">Tokens by kind</div>
              <RankedBars
                label="Tokens by kind"
                bars={kinds.map((line) => ({
                  key: line.kind,
                  label: line.kind,
                  width: share(line.tokens, kinds[0]?.tokens ?? 0),
                  value: compactTokens(line.tokens),
                }))}
              />
            </div>
          </div>
          <details className="tbl">
            <summary>Show as a table</summary>
            <TableScroll>
            <table aria-label="Spend by step">
              <thead>
                <tr>
                  <th>Step</th>
                  <th className="n">Cost</th>
                  <th className="n">Tokens</th>
                </tr>
              </thead>
              <tbody>
                {byDollars.map((line) => (
                  <tr key={line.id}>
                    <td>{line.label}</td>
                    <td className="n">{amount("usd", line.usd)}</td>
                    <td className="n">{amount("tokens", line.tokens)}</td>
                  </tr>
                ))}
                <tr>
                  <th scope="row">Total</th>
                  <th className="n">{amount("usd", total.usd)}</th>
                  <th className="n">{amount("tokens", total.tokens)}</th>
                </tr>
              </tbody>
            </table>
            </TableScroll>
            <TableScroll>
            <table aria-label="Tokens by kind">
              <thead>
                <tr>
                  <th>Kind</th>
                  <th className="n">Tokens</th>
                </tr>
              </thead>
              <tbody>
                {kinds.map((line) => (
                  <tr key={line.kind}>
                    <td>{line.kind}</td>
                    <td className="n">{amount("tokens", line.tokens)}</td>
                  </tr>
                ))}
                <tr>
                  <th scope="row">Total</th>
                  <th className="n">{amount("tokens", kindTotal)}</th>
                </tr>
              </tbody>
            </table>
            </TableScroll>
          </details>
        </>
      )}
    </section>
  );
}
