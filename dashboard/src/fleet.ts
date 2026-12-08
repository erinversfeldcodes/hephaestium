import type { FleetError } from "./api";

export function runs(value: number): string {
  return `${value.toFixed(1)} a day`;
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
