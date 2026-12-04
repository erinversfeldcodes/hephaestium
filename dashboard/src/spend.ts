import type { Run } from "./api";
import { labelsOf } from "./timeline";

/** What one run spent, named as the page names the run. */
export interface SpendLine {
  readonly id: string;
  readonly label: string;
  readonly usd: number;
  readonly tokens: number;
  /** True while the run goes on: its figures are what it has used so far. */
  readonly running: boolean;
}

/** The runs that spent anything, or are still going, each as a line. A run that spent nothing is not a line. */
export function spendLines(runs: readonly Run[]): readonly SpendLine[] {
  const labels = labelsOf(runs);
  return runs
    .filter((run) => run.spend.usd > 0 || run.spend.tokens > 0 || run.spend.running)
    .map((run) => ({ id: run.id, label: labels.get(run.id) ?? run.kind, usd: run.spend.usd, tokens: run.spend.tokens, running: run.spend.running }));
}

/** The lines largest first by dollars or by tokens; a tie keeps the order the runs came in. */
export function ranked(lines: readonly SpendLine[], by: "usd" | "tokens"): readonly SpendLine[] {
  return [...lines].sort((a, b) => b[by] - a[by]);
}

/** A bar's width as a percentage of the largest value, never nothing for a value that is something. */
export function share(value: number, largest: number): number {
  if (largest <= 0 || value <= 0) return 0;
  return Math.max((value / largest) * 100, 1);
}

/** A count of tokens as a person reads it: "1.3M", "250k", "980". Exact figures are in the table. */
export function compactTokens(tokens: number): string {
  if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toFixed(tokens >= 10_000_000 ? 0 : 1)}M`;
  if (tokens >= 1_000) return `${Math.round(tokens / 1_000)}k`;
  return String(Math.round(tokens));
}

export interface KindLine {
  readonly kind: "Input" | "Output" | "Cache write" | "Cache read";
  readonly tokens: number;
}

/** The tokens of all the runs by kind, largest first. Dollars are not split by kind: the ledger holds no such figure. */
export function tokensByKind(runs: readonly Run[]): readonly KindLine[] {
  const sum = (pick: (spend: Run["spend"]["tokensByKind"]) => number) => runs.reduce((n, run) => n + pick(run.spend.tokensByKind), 0);
  const lines: KindLine[] = [
    { kind: "Input", tokens: sum((k) => k.input) },
    { kind: "Output", tokens: sum((k) => k.output) },
    { kind: "Cache write", tokens: sum((k) => k.cacheCreation) },
    { kind: "Cache read", tokens: sum((k) => k.cacheRead) },
  ];
  return lines.sort((a, b) => b.tokens - a.tokens);
}

/** What the lines add up to. */
export function totalOf(lines: readonly SpendLine[]): { readonly usd: number; readonly tokens: number } {
  return { usd: lines.reduce((n, l) => n + l.usd, 0), tokens: lines.reduce((n, l) => n + l.tokens, 0) };
}
