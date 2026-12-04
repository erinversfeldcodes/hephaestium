import type { SpendDay, TicketSummary } from "./api";

/** How many days the page looks over, and how many it is compared with. */
export const WINDOW = 14;

const DAY = 86_400_000;

/** A time as the UTC day the ledger keeps it under: "2026-11-20". */
export function dayOf(time: number): string {
  return new Date(time).toISOString().slice(0, 10);
}

/** The last `count` days up to and including today, oldest first. No day that has not happened is in it. */
export function lastDays(now: number, count: number = WINDOW): readonly string[] {
  return Array.from({ length: count }, (_, i) => dayOf(now - (count - 1 - i) * DAY));
}

export interface Column {
  readonly day: string;
  readonly usd: number;
  readonly today: boolean;
}

/** One spend, in dollars, for each day: the sum across repositories. A day with none is 0, a column of the minimum height and not a gap. */
export function columns(perRepository: ReadonlyMap<string, readonly SpendDay[]>, now: number): readonly Column[] {
  const today = dayOf(now);
  const totals = new Map<string, number>();
  for (const days of perRepository.values()) for (const { day, totals: spent } of days) totals.set(day, (totals.get(day) ?? 0) + (spent["usd"] ?? 0));
  return lastDays(now).map((day) => ({ day, usd: totals.get(day) ?? 0, today: day === today }));
}

/** What each repository spent over the last days, largest first. */
export function byRepository(perRepository: ReadonlyMap<string, readonly SpendDay[]>, now: number): readonly { readonly repository: string; readonly usd: number }[] {
  const window = new Set(lastDays(now));
  return [...perRepository]
    .map(([repository, days]) => ({
      repository,
      usd: days.filter((d) => window.has(d.day)).reduce((n, d) => n + (d.totals["usd"] ?? 0), 0),
    }))
    .sort((a, b) => b.usd - a.usd || a.repository.localeCompare(b.repository));
}

/** The middle value of some numbers, or null for none. */
export function median(values: readonly number[]): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[middle]! : (sorted[middle - 1]! + sorted[middle]!) / 2;
}

export interface Headline {
  /** Spend over the last 14 days, and over the 14 before them. */
  readonly last: number;
  readonly before: number;
  /** The change on the 14 before as a whole percentage, or null when nothing was spent then. */
  readonly change: number | null;
  readonly today: number;
  /** The median spend of a ticket merged in the last 14 days, and how many that is the median of. */
  readonly perTicket: number | null;
  readonly merged: number;
}

/**
 * The figures at the top: spend over the last 14 days and its change on the 14 before, spend
 * today, and what a ticket merged in the last 14 days spent, as the median of what the board
 * says each spent in all.
 */
export function headline(perRepository: ReadonlyMap<string, readonly SpendDay[]>, tickets: readonly TicketSummary[], now: number): Headline {
  const recent = new Set(lastDays(now));
  const earlier = new Set(lastDays(now - WINDOW * DAY));
  let last = 0;
  let before = 0;
  let today = 0;
  for (const days of perRepository.values()) {
    for (const { day, totals } of days) {
      const usd = totals["usd"] ?? 0;
      if (recent.has(day)) last += usd;
      if (earlier.has(day)) before += usd;
      if (day === dayOf(now)) today += usd;
    }
  }
  const mergedRecently = tickets.filter((t) => t.mergedAt !== null && recent.has(dayOf(Date.parse(t.mergedAt))));
  return {
    last,
    before,
    change: before > 0 ? Math.round(((last - before) / before) * 100) : null,
    today,
    perTicket: median(mergedRecently.map((t) => t.spendUsd)),
    merged: mergedRecently.length,
  };
}

/** The change on the 14 days before, in words: "+18% on the 14 before". */
export function changeWords(change: number | null): string {
  if (change === null) return "nothing was spent in the 14 before";
  if (change === 0) return "no change on the 14 before";
  return `${change > 0 ? "+" : "−"}${Math.abs(change)}% on the 14 before`;
}

/** A column's height as a percentage of the tallest, never nothing: a day with no spend is the minimum height. */
export function heightOf(usd: number, tallest: number): number {
  return tallest > 0 ? (usd / tallest) * 100 : 0;
}

/** The day as a person reads it: "Nov 20". */
export function dayWords(day: string): string {
  return new Date(`${day}T12:00:00Z`).toLocaleDateString("en-US", { month: "short", day: "numeric", timeZone: "UTC" });
}
