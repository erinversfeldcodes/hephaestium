import type { SloBudget, SloIndicator, SloStatus } from "./api";

/** Where the repository's documents are read, which is where an alert's runbook is. */
const documents = "https://github.com/erinversfeldcodes/hephaestium/blob/main/";

/** The address of a runbook, given its path from the repository's root. */
export function runbookUrl(path: string): string {
  return documents + path;
}

/** What an indicator measured, in the words its kind is read in. "Unknown" where it has no figure. */
export function valueWords(indicator: SloIndicator): string {
  if (indicator.value === null) return "unknown";
  if (indicator.key === "spend") return `$${indicator.value.toFixed(2)} for each ticket`;
  return `${(indicator.value * 100).toFixed(1)}%`;
}

function quantity(unit: string, value: number): string {
  if (unit === "usd") return `$${value.toFixed(2)}`;
  if (unit === "seconds") return `${(value / 3600).toFixed(1)} hours`;
  // One of a unit is said in the singular: "1 ticket", "2 tickets".
  const named = value === 1 && unit.endsWith("s") ? unit.slice(0, -1) : unit;
  return `${Number.isInteger(value) ? value : value.toFixed(1)} ${named}`;
}

/** What is left of a budget, or how far over it is, in the unit it is kept in. */
export function budgetWords(budget: SloBudget | null): string {
  if (budget === null) return "none, since nothing is measured";
  const used = `${quantity(budget.unit, budget.used)} of ${quantity(budget.unit, budget.allowed)} used`;
  if (budget.remaining < 0) return `burnt: ${used}, over by ${quantity(budget.unit, -budget.remaining)}`;
  return `${Math.round(budget.remainingShare * 100)}% left: ${used}`;
}

/** The state of a budget as a sentence, so that it never rests on colour. */
export function statusWords(status: SloStatus): string {
  switch (status) {
    case "ok":
      return "Within budget";
    case "burnt":
      return "Budget burnt";
    case "unknown":
      return "Unknown";
  }
}

/** The share of the budget left as the meter shows it: none once spent or burnt, all while untouched. */
export function meterValue(budget: SloBudget): number {
  return Math.min(Math.max(budget.remainingShare, 0), 1);
}

/** The window as a person reads it: whole days, and the day it ends on. */
export function windowWords(days: number, to: string): string {
  const end = new Date(to);
  const ending = Number.isNaN(end.getTime()) ? to : end.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
  return `the last ${days} ${days === 1 ? "day" : "days"}, to ${ending}`;
}
