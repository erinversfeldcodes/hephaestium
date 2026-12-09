import { CHANGE_SIZES, OUTCOME_GROUPS, TICKET_SIZES, type ChangeSize, type OutcomeGroup, type TicketSize } from "./api";
import { parseRepository } from "./repository";

export type Route =
  | { readonly page: "board" }
  | { readonly page: "queue" }
  | { readonly page: "run"; readonly id: string }
  | { readonly page: "ticket"; readonly repository: string; readonly number: number }
  | { readonly page: "spend"; readonly repository: string | null }
  | { readonly page: "workers" }
  | { readonly page: "health"; readonly days: number | null }
  | { readonly page: "fleet"; readonly slots: number | null }
  | { readonly page: "labelling"; readonly repository: string | null }
  | { readonly page: "outcomes"; readonly group: OutcomeGroup; readonly changeSize: ChangeSize | null; readonly ticketSize: TicketSize | null }
  | { readonly page: "not-found" };

/** The repository an address asks for, or none when it names none or one that is not `owner/name`. */
function askedRepository(search: string): string | null {
  const asked = new URLSearchParams(search).get("repository");
  return asked !== null && parseRepository(asked) !== null ? asked : null;
}

/** The page an address names. */
export function parseRoute(pathname: string, search: string): Route {
  const segments = pathname.split("/").filter((segment) => segment !== "");

  // The board is the home page; its own address names it too.
  if (segments.length === 0) return { page: "board" };

  if (segments[0] === "tickets" && segments.length === 4) {
    const [, owner, name, raw] = segments;
    const number = Number(raw);
    if (parseRepository(`${owner}/${name}`) !== null && /^[0-9]+$/.test(raw ?? "") && Number.isSafeInteger(number) && number > 0) {
      return { page: "ticket", repository: `${owner}/${name}`, number };
    }
  }

  if (segments[0] === "board" && segments.length === 1) return { page: "board" };

  if (segments[0] === "queue" && segments.length === 1) return { page: "queue" };

  if (segments[0] === "workers" && segments.length === 1) return { page: "workers" };

  if (segments[0] === "fleet" && segments.length === 1) {
    const asked = new URLSearchParams(search).get("slots");
    const slots = asked !== null && /^[0-9]+$/.test(asked) ? Number(asked) : null;
    // A number of slots the control plane would refuse is none: the page shows the connected ones.
    return { page: "fleet", slots: slots !== null && slots >= 1 && slots <= 64 ? slots : null };
  }

  if (segments[0] === "health" && segments.length === 1) {
    const asked = new URLSearchParams(search).get("days");
    const days = asked !== null && /^[0-9]+$/.test(asked) ? Number(asked) : null;
    // A window the control plane would refuse is no window: the page shows its own.
    return { page: "health", days: days !== null && days >= 1 && days <= 90 ? days : null };
  }

  if (segments[0] === "labelling" && segments.length === 1) {
    return { page: "labelling", repository: askedRepository(search) };
  }

  // What the address does not say, or says wrongly, is what the page starts from: by skill, every size.
  if (segments[0] === "outcomes" && segments.length === 1) {
    const asked = new URLSearchParams(search);
    return {
      page: "outcomes",
      group: OUTCOME_GROUPS.find((group) => group === asked.get("group")) ?? "skill",
      changeSize: CHANGE_SIZES.find((size) => size === asked.get("change")) ?? null,
      ticketSize: TICKET_SIZES.find((size) => size === asked.get("ticket")) ?? null,
    };
  }

  if (segments[0] === "runs" && segments.length === 2 && /^[A-Za-z0-9_-]+$/.test(segments[1] ?? "")) {
    return { page: "run", id: segments[1] ?? "" };
  }

  if (segments[0] === "spend" && segments.length === 1) {
    return { page: "spend", repository: askedRepository(search) };
  }

  return { page: "not-found" };
}

export function ticketPath(repository: string, number: number): string {
  return `/tickets/${repository}/${number}`;
}

export function spendPath(repository: string | null): string {
  return repository === null ? "/spend" : `/spend?repository=${encodeURIComponent(repository)}`;
}

/** The health page, over its own window where one is named. */
export function healthPath(days: number | null): string {
  return days === null ? "/health" : `/health?days=${days}`;
}

export function fleetPath(slots: number | null): string {
  return slots === null ? "/fleet" : `/fleet?slots=${slots}`;
}

/** The outcomes page for a grouping and, where narrowed, one change size and one ticket size. */
export function outcomesPath(group: OutcomeGroup, changeSize: ChangeSize | null, ticketSize: TicketSize | null): string {
  const asked = new URLSearchParams({ group });
  if (changeSize !== null) asked.set("change", changeSize);
  if (ticketSize !== null) asked.set("ticket", ticketSize);
  return `/outcomes?${asked.toString()}`;
}

export function runPath(id: string): string {
  return `/runs/${id}`;
}

export function labellingPath(repository: string | null): string {
  return repository === null ? "/labelling" : `/labelling?repository=${encodeURIComponent(repository)}`;
}
