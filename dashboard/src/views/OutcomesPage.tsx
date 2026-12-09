import { OUTCOME_GROUPS, CHANGE_SIZES, TICKET_SIZES, type ChangeSize, type Client, type OutcomeGroup, type OutcomeReport, type OutcomeRow, type Stat, type TicketSize } from "../api";
import { Link } from "../Link";
import { oneDecimal, usd } from "../format";
import { keyed } from "../keys";
import { changeWords, hours, judgedWords, mean, rateWords, sample, ticketWords } from "../outcomes";
import { outcomesPath } from "../route";
import { TableScroll } from "../TableScroll";
import { Shown, useRemote } from "../useRemote";

/** How far back the page looks: the tickets first run in these days. */
export const DAYS = 28;

const GROUP_WORDS: Readonly<Record<OutcomeGroup, string>> = { skill: "Skill", lens: "Lens", release: "Release", model: "Model" };

export function OutcomesPage({
  client,
  group,
  changeSize,
  ticketSize,
}: {
  readonly client: Client;
  readonly group: OutcomeGroup;
  readonly changeSize: ChangeSize | null;
  readonly ticketSize: TicketSize | null;
}) {
  const report = useRemote(() => client.outcomes(group, DAYS, { changeSize, ticketSize }), [client, group, changeSize, ticketSize]);

  return (
    <section aria-labelledby="outcomes-heading">
      <h2 id="outcomes-heading">Outcomes</h2>
      <nav aria-label="Compare by">
        <span>Compare by </span>
        {OUTCOME_GROUPS.map((each) => (
          <Choice key={each} label={GROUP_WORDS[each]} to={outcomesPath(each, changeSize, ticketSize)} current={each === group} />
        ))}
      </nav>
      <nav aria-label="Change size">
        <span>Change size </span>
        <Choice label="Any" to={outcomesPath(group, null, ticketSize)} current={changeSize === null} />
        {CHANGE_SIZES.map((size) => (
          <Choice key={size} label={size} to={outcomesPath(group, size, ticketSize)} current={changeSize === size} />
        ))}
      </nav>
      <nav aria-label="Ticket size">
        <span>Ticket size </span>
        <Choice label="Any" to={outcomesPath(group, changeSize, null)} current={ticketSize === null} />
        {TICKET_SIZES.map((size) => (
          <Choice key={size} label={size} to={outcomesPath(group, changeSize, size)} current={ticketSize === size} />
        ))}
      </nav>
      <Shown state={report}>{(loaded) => <Report report={loaded} />}</Shown>
    </section>
  );
}

function Choice({ label, to, current }: { readonly label: string; readonly to: string; readonly current: boolean }) {
  return (
    <>
      <Link to={to} current={current}>
        {label}
      </Link>{" "}
    </>
  );
}

function bandList(bands: Readonly<Record<string, string>>) {
  return (
    <ul>
      {Object.entries(bands)
        .filter(([band]) => band !== "measured_by")
        .map(([band, said]) => (
          <li key={band}>{`${band}: ${said}`}</li>
        ))}
    </ul>
  );
}

function Report({ report }: { readonly report: OutcomeReport }) {
  const narrowed = [report.changeSize && `change size ${report.changeSize}`, report.ticketSize && `ticket size ${report.ticketSize}`].filter(Boolean).join(" and ");
  if (report.tickets === 0) {
    return <p>{`No ticket${narrowed ? ` of ${narrowed}` : ""} was first run in the last ${report.days} days.`}</p>;
  }
  const rows = [report.all, ...report.groups];
  return (
    <>
      <p className="sub">
        {`Tickets first run in the last ${report.days} days: ${report.tickets}${narrowed ? `, of ${narrowed}` : ""}. A ticket is counted under each ${report.group} it had, so the rows can add up to more. "unknown" is the tickets that recorded none.`}
      </p>
      <section className="panel" aria-labelledby="outcomes-table-heading">
        <h3 id="outcomes-table-heading">{`By ${report.group}`}</h3>
        <TableScroll>
          <table aria-label={`Outcomes by ${report.group}`}>
            <thead>
              <tr>
                <th>{GROUP_WORDS[report.group]}</th>
                <th className="n">Tickets</th>
                <th className="n">Delivered</th>
                <th className="n">Review rounds</th>
                <th className="n">Rework</th>
                <th className="n">Cost</th>
                <th className="n">Time to merge</th>
                <th className="n">After the merge</th>
                <th>Change size</th>
                <th>Ticket size</th>
                <th>Later fixes</th>
                <th>Base checks</th>
              </tr>
            </thead>
            <tbody>
              {keyed(rows, (row) => row.name).map(([key, row], index) => (
                <Line key={key} row={row} all={index === 0} />
              ))}
            </tbody>
          </table>
        </TableScroll>
      </section>
      <section className="panel" aria-labelledby="outcomes-bands-heading">
        <h3 id="outcomes-bands-heading">What the sizes are</h3>
        <p className="sub">{`Change size is ${report.bands.change["measured_by"] ?? ""}.`}</p>
        {bandList(report.bands.change)}
        <p className="sub">{`Ticket size is ${report.bands.ticket["measured_by"] ?? ""}.`}</p>
        {bandList(report.bands.ticket)}
        <p className="sub">{laterFixesWords(report.laterFixes)}</p>
        <p className="sub">{leftOutWords(report.leftOutForRedBase)}</p>
      </section>
    </>
  );
}

function Line({ row, all }: { readonly row: OutcomeRow; readonly all: boolean }) {
  const { delivery } = row;
  return (
    <tr>
      <th scope="row">{all ? "All tickets" : row.name}</th>
      <td className="n">{row.tickets}</td>
      <td className="n">
        {rateWords(delivery.rate)}
        <Note>{`${delivery.delivered} delivered, ${delivery.notDelivered} not, ${delivery.open} open`}</Note>
      </td>
      <Measure stat={row.reviewRounds} format={oneDecimal} />
      <Measure stat={row.rework} format={oneDecimal} />
      <Measure stat={row.costUsd} format={usd} />
      <Measure stat={row.hoursToMerge} format={hours} />
      <td className="n">
        {rateWords(row.postMerge.rate)}
        <Note>{`met; ${judgedWords(row)}`}</Note>
      </td>
      <td>{changeWords(row)}</td>
      <td>{ticketWords(row)}</td>
      <LaterFixes fixes={row.laterFixes} />
      <BaseChecks base={row.baseChecks} />
    </tr>
  );
}

function Measure({ stat, format }: { readonly stat: Stat; readonly format: (value: number) => string }) {
  return (
    <td className="n">
      {mean(stat, format)}
      <Note>{sample(stat)}</Note>
    </td>
  );
}

function Note({ children }: { readonly children: string }) {
  return (
    <>
      <br />
      <small className="sub">{children}</small>
    </>
  );
}

/** What the report says of where later fixes are read, so that a repository not read is never taken for one with no fixes. */
function laterFixesWords(status: OutcomeReport["laterFixes"]): string {
  if (status.status === "not_read" || status.repositories.length === 0) {
    return "Later fixes are not read in any repository, so every ticket's are unknown.";
  }
  return `Later fixes are read for ${status.repositories.join(", ")}, and a person's commit counts as a fix of a change for ${status.windowDays} days after its merge. A ticket of any other repository is not read, so its later fixes are unknown.`;
}

/** How many tickets the failure comparison leaves out, and why: a change merged onto a base whose checks were already red may fail for the base's sake. A base that could not be read is counted as unknown, never as green. */
function leftOutWords(left: number): string {
  const tickets = `${left} ${left === 1 ? "ticket is" : "tickets are"}`;
  return `${tickets} left out of the comparison of later fixes and of what came after the merge, because the change merged onto a base whose checks were already red. A ticket whose base could not be read is counted and shown as unknown.`;
}

/** The base state of a row's merged tickets, and how many are left out for it; an unknown base is said to be unknown. */
function BaseChecks({ base }: { readonly base: OutcomeRow["baseChecks"] }) {
  return (
    <td>
      {`${base.green} green, ${base.red} red, ${base.unknown} unknown`}
      <Note>{`${base.leftOut} left out for a red base`}</Note>
    </td>
  );
}

/** How many of the tickets known had a later fix and of what kind; what is unknown is said beside it and never counted as none. */
function LaterFixes({ fixes }: { readonly fixes: OutcomeRow["laterFixes"] }) {
  const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
  return (
    <td>
      {fixes.known === 0 ? (
        "none known"
      ) : (
        <>
          {`${fixes.withAny} of ${fixes.known} known had one`}
          <Note>{`${plural(fixes.revert, "revert", "reverts")}, ${plural(fixes.followUpTicket, "follow-up ticket", "follow-up tickets")}, ${fixes.personFix} ${fixes.personFix === 1 ? "fix" : "fixes"} by a person`}</Note>
        </>
      )}
      <Note>{`${fixes.unknown} unknown`}</Note>
      {fixes.leftOut > 0 ? <Note>{`${fixes.leftOut} left out for a red base`}</Note> : null}
    </td>
  );
}
