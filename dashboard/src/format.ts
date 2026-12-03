import type { Totals } from "./api";

const counts = new Intl.NumberFormat("en-US");

/** One amount in its own unit. */
export function amount(unit: string, value: number): string {
  if (unit === "usd") return `$${value.toFixed(2)}`;
  return `${counts.format(value)} ${unit}`;
}

/** Each unit on its own, joined: dollars and tokens are never added to each other. */
export function amounts(totals: Totals): string {
  const parts = Object.entries(totals).map(([unit, value]) => amount(unit, value));
  return parts.length === 0 ? "nothing" : parts.join(" and ");
}

/** A time as the person's browser writes it, or a dash for none. */
export function when(time: string | null): string {
  if (time === null) return "-";
  const date = new Date(time);
  return Number.isNaN(date.getTime()) ? time : date.toLocaleString();
}

/** How long ago, as a person says it: "40 min ago", "2 h ago", "yesterday". `at` is a time in ms, 0 or NaN where none is known. */
export function ago(at: number, now: number): string {
  if (at === 0 || Number.isNaN(at)) return "at an unknown time";
  const minutes = Math.max(0, Math.floor((now - at) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.floor(hours / 24);
  return days === 1 ? "yesterday" : `${days} days ago`;
}

/** A word the control plane writes in snake case, as words: "cannot_judge" becomes "cannot judge". */
export function unsnake(word: string): string {
  return word.replaceAll("_", " ");
}
