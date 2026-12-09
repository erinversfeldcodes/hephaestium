import type { Gate, ReviewEffort, Run } from "./api";
import { labelsOf } from "./timeline";

/** Where a lens is: still reading, found nothing, or found something that was fixed or is left. */
export type LensState = "reading" | "none" | "found";

export interface LensRow {
  readonly lens: string;
  readonly state: LensState;
  readonly found: number;
  readonly fixed: number;
  readonly left: number;
}

const waiting = ["queued", "preparing", "running", "gating"];

/**
 * Each lens that has read the ticket or is reading it: what it found, how much of that a later
 * revision fixed and how much is left. A lens whose review is still going is reading, whatever it
 * has found so far; one that is done and found nothing found none.
 */
export function lensRows(effort: ReviewEffort, runs: readonly Run[]): readonly LensRow[] {
  const reading = new Set(runs.filter((run) => run.kind === "review" && run.lens != null && waiting.includes(run.state)).map((run) => run.lens as string));
  const names = [...new Set([...effort.lenses.map((l) => l.lens), ...runs.flatMap((run) => (run.kind === "review" && run.lens != null ? [run.lens] : []))])].sort();
  return names.map((lens) => {
    const seen = effort.lenses.find((l) => l.lens === lens);
    const found = seen?.found ?? 0;
    return {
      lens,
      state: reading.has(lens) ? "reading" : found === 0 ? "none" : "found",
      found,
      fixed: seen?.resolved ?? 0,
      left: seen?.remaining ?? 0,
    };
  });
}

/** What a lens's bar says in words, so that the bar adds only the sight of it. */
export function lensWords(row: LensRow): string {
  const tally = `${row.fixed} fixed · ${row.left} left`;
  if (row.state === "reading") return row.found === 0 ? "reading now" : `reading now · ${tally}`;
  return row.state === "none" ? "none" : tally;
}

export interface GateHistory {
  readonly name: string;
  /** The outcome of the gate in each run that kept it, oldest first, with what the run is called. */
  readonly outcomes: readonly { readonly label: string; readonly outcome: string }[];
}

/** Each gate's outcome across the runs that kept it, in the order the gates first appear. */
export function gateHistories(runs: readonly Run[], gates: ReadonlyMap<string, readonly Gate[]>): readonly GateHistory[] {
  const labels = labelsOf(runs);
  const byName = new Map<string, { label: string; outcome: string }[]>();
  for (const run of runs) {
    for (const gate of gates.get(run.id) ?? []) {
      const list = byName.get(gate.name) ?? [];
      list.push({ label: labels.get(run.id) ?? run.kind, outcome: gate.outcome ?? "not recorded" });
      byName.set(gate.name, list);
    }
  }
  return [...byName].map(([name, outcomes]) => ({ name, outcomes }));
}

/** A gate's history in words: "passed in all 3 runs", or "failed (Implementation), then passed (Revision 1)". */
export function historyWords(history: GateHistory): string {
  const { outcomes } = history;
  const same = outcomes.every((o) => o.outcome === outcomes[0]?.outcome);
  if (same) return `${outcomes[0]?.outcome} in ${outcomes.length === 1 ? "its only run" : `all ${outcomes.length} runs`}`;
  return outcomes.map((o) => `${o.outcome} (${o.label})`).join(", then ");
}
