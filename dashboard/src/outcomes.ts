import { CHANGE_SIZES, TICKET_SIZES, type OutcomeRow, type Stat } from "./api";

/** A share as a whole percentage, or a dash where nothing was decided. */
export function percent(rate: number | null): string {
  return rate === null ? "-" : `${Math.round(rate * 100)}%`;
}

/** What a measure's mean is a mean of: "of 12 known, 2 unknown". The sample is never left out of sight. */
export function sample(stat: Stat): string {
  return `of ${stat.known} known, ${stat.unknown} unknown`;
}

/** A measure's mean, or a dash where none is known, in the unit it is measured in. */
export function mean(stat: Stat, format: (value: number) => string): string {
  return stat.mean === null ? "-" : format(stat.mean);
}

export const dollars = (value: number): string => `$${value.toFixed(2)}`;
export const oneDecimal = (value: number): string => value.toFixed(1);
export const hours = (value: number): string => `${value.toFixed(1)} h`;

/** The bands a row's tickets fall in, each with its count, in the order of the bands: "small 5, medium 4, large 1, unknown 2". */
export function sizeWords(counts: Readonly<Record<string, number>>, bands: readonly string[]): string {
  return bands.map((band) => `${band} ${counts[band] ?? 0}`).join(", ");
}

export const changeWords = (row: OutcomeRow): string => sizeWords(row.changeSizes, CHANGE_SIZES);
export const ticketWords = (row: OutcomeRow): string => sizeWords(row.ticketSizes, TICKET_SIZES);

/** How many tickets were judged after their merge, of the ones that merged: "7 judged, 1 not yet". */
export function judgedWords(row: OutcomeRow): string {
  const { met, notMet, owed, other, unjudged } = row.postMerge;
  return `${met + notMet + owed + other} judged, ${unjudged} not yet`;
}
