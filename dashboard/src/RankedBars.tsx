import type { ReactNode } from "react";

export interface Bar {
  readonly key: string;
  readonly label: ReactNode;
  /** The bar's width as a percentage of the largest. */
  readonly width: number;
  /** What the bar is: its number, said beside it, so that nothing depends on the bar. */
  readonly value: ReactNode;
}

/**
 * Bars ranked largest first, in plain markup: the largest in the accent colour, the others grey,
 * each ending in its figure. The figure is in words beside the bar, so a bar only adds the sight
 * of how the rows compare.
 */
export function RankedBars({ bars, label }: { readonly bars: readonly Bar[]; readonly label: string }) {
  return (
    <ul className="hb" aria-label={label}>
      {bars.map((bar, index) => (
        <li key={bar.key}>
          <span className="lbl">{bar.label}</span>
          <span className="t" aria-hidden="true">
            <i className={index === 0 ? "top" : undefined} style={{ width: `${bar.width}%` }} />
          </span>
          <span className="v">{bar.value}</span>
        </li>
      ))}
    </ul>
  );
}
