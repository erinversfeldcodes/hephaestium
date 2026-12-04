import type { Run } from "./api";
import { labelsOf } from "./timeline";

/** One step of a ticket and what ran it. A value the run was kept without is null, and is shown as unknown, never filled in from what is set today. */
export interface RanRow {
  readonly id: string;
  readonly label: string;
  /** The skills the step loaded, null when what ran it is not known, empty when it is known and none was recorded. */
  readonly skills: readonly string[] | null;
  /** The lens of a review. */
  readonly lens: string | null;
  readonly release: string | null;
  readonly build: string | null;
  /** True when the step ran under another release, or another build, than the latest step that has one. */
  readonly releaseDiffers: boolean;
  readonly buildDiffers: boolean;
}

export interface Ran {
  readonly rows: readonly RanRow[];
  /** One line saying whether every step ran under the same release and build, and if not, what changed. */
  readonly line: string;
  /** What ran the ticket most recently, for the cells at the top: null where nothing recorded it. */
  readonly release: string | null;
  readonly planeBuild: string | null;
  readonly executorBuild: string | null;
  /** True when more than one release, or more than one build, ran the ticket. */
  readonly moved: boolean;
}

const short = (commit: string | null): string | null => (commit === null || commit === "" ? null : commit.slice(0, 7));

function distinct(values: readonly (string | null)[]): readonly string[] {
  return [...new Set(values.filter((value): value is string => value !== null))];
}

/** What ran each step of a ticket, and whether it was the same for all. The runs are given oldest first. */
export function ranWith(runs: readonly Run[]): Ran {
  const labels = labelsOf(runs);
  const facts = runs.map((run) => {
    const executor = run.provenance.executor;
    const plane = run.provenance.controlPlane;
    return {
      run,
      release: executor.known ? (executor.athenaeumTag === "" ? null : executor.athenaeumTag) : null,
      build: executor.known ? short(executor.commit) : null,
      planeBuild: plane.known ? short(plane.commit) : null,
    };
  });
  const releases = distinct(facts.map((f) => f.release));
  const builds = distinct(facts.map((f) => f.build));
  const latestRelease = releases.at(-1) ?? null;
  const latestBuild = builds.at(-1) ?? null;

  const rows = facts.map(({ run, release, build }): RanRow => {
    const executor = run.provenance.executor;
    return {
      id: run.id,
      label: labels.get(run.id) ?? run.kind,
      skills: executor.known ? executor.skills : null,
      lens: run.kind === "review" ? (run.lens ?? null) : null,
      release,
      build,
      releaseDiffers: release !== null && release !== latestRelease,
      buildDiffers: build !== null && build !== latestBuild,
    };
  });

  const unknown = rows.filter((row) => row.release === null && row.build === null).length;
  const changed = [
    releases.length > 1 ? `The Athenaeum release changed while the ticket was running: ${releases.join(", then ")}.` : null,
    builds.length > 1 ? `The heph build changed while the ticket was running: ${builds.join(", then ")}.` : null,
  ].filter((part): part is string => part !== null);

  let line: string;
  if (rows.length === 0 || unknown === rows.length) {
    line = "Nothing recorded what ran these steps, so each reads unknown. It is never filled in from today's setting.";
  } else if (changed.length > 0) {
    line = changed.join(" ");
  } else {
    line = "The same release and build ran every step of this ticket.";
  }
  if (unknown > 0 && unknown < rows.length) line += ` ${unknown} ${unknown === 1 ? "step" : "steps"} did not record what ran it.`;

  const planeBuilds = distinct(facts.map((f) => f.planeBuild));
  return {
    rows,
    line,
    release: latestRelease,
    planeBuild: planeBuilds.at(-1) ?? null,
    executorBuild: latestBuild,
    moved: releases.length > 1 || builds.length > 1,
  };
}
