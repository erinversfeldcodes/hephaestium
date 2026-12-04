import type { FleetError } from "./api";

/** A length of time as a person reads it: seconds under a minute, then minutes, then hours. */
export function span(seconds: number): string {
  if (seconds < 60) return `${Math.round(seconds)} s`;
  if (seconds < 3600) return `${(seconds / 60).toFixed(1)} min`;
  return `${(seconds / 3600).toFixed(1)} hours`;
}

export function runs(value: number): string {
  return `${value.toFixed(1)} a day`;
}

export function dollars(value: number): string {
  return `$${value.toFixed(2)}`;
}

/** The error of a prediction as a signed share of what happened, or why there is none. */
export function errorWords(figure: FleetError | null): string {
  if (figure === null) return "not predicted";
  if (figure.error === null) {
    return figure.actual === null || figure.actual === 0 ? "nothing happened to compare with" : "not predicted";
  }
  const share = figure.error * 100;
  return `${share >= 0 ? "+" : "-"}${Math.abs(share).toFixed(1)}%`;
}

/** The share as a percent, for a failure rate or an error. */
export function percent(share: number): string {
  return `${(share * 100).toFixed(1)}%`;
}
