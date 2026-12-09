import type { ReactNode } from "react";

/** One figure with its name above it and a note under it. */
export function Tile({ name, value, note }: { readonly name: string; readonly value: ReactNode; readonly note: string }) {
  return (
    <div className="tile">
      <div className="k">{name}</div>
      <div className="v">{value}</div>
      <div className="d">{note}</div>
    </div>
  );
}
