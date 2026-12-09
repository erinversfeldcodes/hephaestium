import { unsnake } from "./format";

/**
 * What a run's state is called on the page, and what it means. A run is described by what it did:
 * queued, running, finished, failed or cancelled. "Done" and the other words that say where a
 * ticket stands are the ticket's (see `ticketstate.ts`) and never a run's.
 */
export interface RunWord {
  /** One of queued, running, finished, failed, cancelled; a state not known here is shown as the control plane wrote it. */
  readonly word: string;
  readonly meaning: string;
  /** How the bar for the run is coloured. */
  readonly tone: "running" | "ok" | "bad" | "idle";
}

const finished: RunWord = { word: "finished", meaning: "The run completed. It says nothing of whether the ticket is done.", tone: "ok" };
const running: RunWord = { word: "running", meaning: "An agent is working on it now.", tone: "running" };

const words: Readonly<Record<string, RunWord>> = {
  queued: { word: "queued", meaning: "Waiting for a worker to take it.", tone: "idle" },
  preparing: running,
  running,
  gating: { word: "running", meaning: "The agent has finished and the gates are being run.", tone: "running" },
  blocked: { word: "finished", meaning: "The run stopped to ask a question and has ended. The ticket waits for a person.", tone: "idle" },
  completed: finished,
  // Older records and other tools write a completed run as succeeded or done; on this page it is finished.
  succeeded: finished,
  done: finished,
  failed: { word: "failed", meaning: "The run ended in failure.", tone: "bad" },
  cancelled: { word: "cancelled", meaning: "The run was cancelled, or handed back when its worker stopped.", tone: "bad" },
  timed_out: { word: "failed", meaning: "The run took longer than it was allowed.", tone: "bad" },
  pushed: { word: "running", meaning: "The branch is pushed; its pull request will be opened at the next pass.", tone: "idle" },
  opening: { word: "running", meaning: "The branch is pushed and its pull request is being opened.", tone: "idle" },
  limited: { word: "queued", meaning: "Claude's usage limit stopped it, and the work was queued again.", tone: "idle" },
};

/** A run's state in run words; a state not known here is shown as it is, with no claim about it. */
export function runWord(state: string): RunWord {
  return words[state] ?? { word: unsnake(state), meaning: "The control plane's own state for this run.", tone: "idle" };
}

/** Whether a run is going on now. */
export function isActive(state: string): boolean {
  return runWord(state).tone === "running";
}

const cancellable: readonly string[] = ["queued", "preparing", "running", "gating"];

/** Whether a run in this state can be cancelled: it is waiting for a worker, or an agent is working on it. One that has ended, or is only waiting for its pull request, cannot. */
export function canCancel(state: string): boolean {
  return cancellable.includes(state);
}

const judgingKinds: readonly string[] = ["completeness", "gap"];

/** Whether a workload of this kind judges a ticket, as a completeness check or a gap check does. */
export function isJudgingKind(kind: string): boolean {
  return judgingKinds.includes(kind);
}
