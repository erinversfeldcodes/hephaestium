import type { Totals } from "./api";

const counts = new Intl.NumberFormat("en-US");

/** Dollars and cents: "$1.50". */
export const usd = (value: number): string => `$${value.toFixed(2)}`;

/** A figure to one decimal place. */
export const oneDecimal = (value: number): string => value.toFixed(1);

/**
 * A share from 0 to 1 as a percentage with `digits` decimals. With none it is rounded to the nearest
 * whole percent, one half going up, so that a share reads as the nearest whole number.
 */
export function percent(share: number, digits = 0): string {
  return `${digits === 0 ? Math.round(share * 100) : (share * 100).toFixed(digits)}%`;
}

/** A length of time as a person reads it: seconds under a minute, then minutes, then hours. */
export function span(seconds: number): string {
  if (seconds < 60) return `${Math.round(seconds)} s`;
  if (seconds < 3600) return `${oneDecimal(seconds / 60)} min`;
  return `${oneDecimal(seconds / 3600)} hours`;
}

/** One amount in its own unit. */
export function amount(unit: string, value: number): string {
  if (unit === "usd") return usd(value);
  return `${counts.format(value)} ${unit}`;
}

/** Each unit on its own, joined: dollars and tokens are never added to each other. */
export function amounts(totals: Totals): string {
  const parts = Object.entries(totals).map(([unit, value]) => amount(unit, value));
  return parts.length === 0 ? "nothing" : parts.join(" and ");
}

/** Bytes as gigabytes of a thousand million, to one place and none when whole: "4.1", "5". "unknown" where none is known. */
export function gigabytes(bytes: number | null): string {
  if (bytes === null) return "unknown";
  const tenths = Math.round(bytes / 100_000_000);
  return tenths % 10 === 0 ? String(tenths / 10) : (tenths / 10).toFixed(1);
}

/** Bytes in the largest unit of a thousand that keeps the number at one or more, to one place and none when whole: "20 KB", "1.5 GB", "0 B". */
export function size(bytes: number): string {
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const tenths = Math.round(value * 10) / 10;
  return `${Number.isInteger(tenths) ? String(tenths) : tenths.toFixed(1)} ${units[unit]}`;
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
