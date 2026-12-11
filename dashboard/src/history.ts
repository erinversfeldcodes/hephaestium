import type { Gate, Place, PullRequest, Pushed, ReviewEffort, Run, Trigger } from "./api";
import { ago, amount, unsnake } from "./format";
import { isJudgingKind, runWord } from "./runwords";
import { span } from "./timeline";
import type { StepId, Track } from "./track";
import { judgedHeadline } from "./verdict";

/** What a step's marker says: it went well, it went wrong, or it is happening or still to be read. */
export type Mark = "ok" | "bad" | "run";

/** A finding a review round made, with what became of it. */
export interface HistoryFinding {
  readonly title: string;
  readonly severity: string | null;
  readonly blocking: boolean;
  readonly lens: string;
  readonly place: string | null;
  readonly commentUrl: string | null;
  /** Fixed by a revision (its number, or null where none can be named) or still open. */
  readonly status: { readonly kind: "fixed"; readonly revision: number | null } | { readonly kind: "open" };
}

export type StepBody =
  | { readonly kind: "run"; readonly run: Run; readonly sentence: string; readonly commit: Pushed | null }
  | { readonly kind: "gate"; readonly gate: Gate; readonly startsRevision: boolean }
  | {
      readonly kind: "review";
      readonly sentence: string;
      readonly lenses: readonly { readonly lens: string; readonly runId: string; readonly word: string }[];
      readonly findings: readonly HistoryFinding[] | null;
    }
  | { readonly kind: "checks"; readonly sentence: string; readonly pullRequest: PullRequest }
  | { readonly kind: "merged"; readonly sentence: string; readonly pullRequest: PullRequest };

export interface HistoryStep {
  /** The step's address on the page: `step-` and what it is. */
  readonly key: string;
  /** The runs the step stands for, so that a bar in the Runs panel can link to it. */
  readonly runIds: readonly string[];
  readonly title: string;
  /** Why a revision started, or null. */
  readonly why: string | null;
  /** What is known of the step in a few words: how long, what it cost. What is not known is left out. */
  readonly facts: readonly string[];
  readonly mark: Mark;
  readonly body: StepBody;
}

export interface History {
  readonly steps: readonly HistoryStep[];
  /** What comes next, in a sentence, or null when nothing does. */
  readonly next: string | null;
}

export interface HistoryInput {
  readonly runs: readonly Run[];
  /** The gates each run kept, by the run's id. A run not in here kept none, or they could not be read. */
  readonly gates: ReadonlyMap<string, readonly Gate[]>;
  /** The review effort, or null when it could not be read: findings are then left out. */
  readonly effort: ReviewEffort | null;
  readonly pullRequest: PullRequest | null;
  readonly mergedAt: string | null;
  readonly track: Track;
  readonly now: number;
}

/** Why a revision started, in words: "because format-rust failed". Null when it is not known. */
export function triggerWords(trigger: Trigger | null): string | null {
  if (trigger === null) return null;
  switch (trigger.kind) {
    case "gate_failed":
      return `because ${trigger.gate} failed`;
    case "review_blocked":
      return `because review found ${trigger.findings} ${trigger.findings === 1 ? "issue" : "issues"} that ${trigger.findings === 1 ? "blocks" : "block"}`;
    case "checks_failed":
      return trigger.checks.length === 0 ? "because checks failed" : `because ${trigger.checks.join(" and ")} failed`;
    case "base_moved":
      return "because main moved";
    case "unknown":
      return null;
  }
}

/** A finding's place as "path:line", or just the path. */
export function placeWords(place: Place | null): string | null {
  if (place === null) return null;
  return place.line === null ? place.path : `${place.path}:${place.line}`;
}

/**
 * The gate a run stopped at, from the run itself. What the gate printed is added when the gates
 * were read; a run whose gates were not read still names its gate, with no output.
 */
function gateOf(run: Run, kept: readonly Gate[]): Gate | undefined {
  if (run.failedGate === null) return undefined;
  return (
    kept.find((gate) => gate.name === run.failedGate) ?? {
      name: run.failedGate,
      outcome: "failed",
      reason: null,
      ciCheck: null,
      durationMs: null,
      exitCode: null,
      output: null,
      omittedLines: 0,
    }
  );
}

function list(words: readonly string[]): string {
  if (words.length <= 1) return words.join("");
  return `${words.slice(0, -1).join(", ")} and ${words.at(-1)}`;
}

function markOf(state: string): Mark {
  const tone = runWord(state).tone;
  if (tone === "bad") return "bad";
  return tone === "ok" ? "ok" : "run";
}

function durationOf(run: Run, now: number): string | null {
  if (run.startedAt === null) return null;
  const start = Date.parse(run.startedAt);
  if (Number.isNaN(start)) return null;
  if (run.finishedAt === null) return runWord(run.state).tone === "running" ? `${span(now - start)} so far` : null;
  const end = Date.parse(run.finishedAt);
  return Number.isNaN(end) ? null : span(end - start);
}

function costOf(run: Run): string | null {
  if (!(run.spend.usd > 0)) return null;
  return `${amount("usd", run.spend.usd)}${run.spend.running ? " so far" : ""}`;
}

function sentenceOf(run: Run, gate: Gate | undefined): string {
  const word = runWord(run.state).word;
  const pushed = run.pushed === null ? "" : ` and pushed commit ${run.pushed.sha.slice(0, 7)}`;
  if (run.state === "blocked") return "The run stopped to ask a question.";
  if (word === "finished") return `The run finished${pushed}.`;
  if (word === "failed") return gate === undefined ? "The run failed." : `The run failed at the gate ${gate.name}.`;
  if (word === "cancelled") return "The run was cancelled.";
  if (word === "queued") return "The run is waiting for a worker.";
  return "The run is still going.";
}

function titleOf(run: Run, revision: number, word: string): string {
  switch (run.kind) {
    case "implementation":
      return { finished: "Implemented", running: "Implementing", failed: "Implementation failed", cancelled: "Implementation cancelled", queued: "Implementation queued" }[word] ?? "Implementation";
    case "revision":
      return `Revision ${revision}`;
    case "completeness":
      return run.state === "completed" && run.verdict ? judgedHeadline(run.verdict) : word === "finished" ? "Judged" : "Judging";
    case "gap":
      return "Question";
    default:
      return unsnake(run.kind).replace(/^./, (c) => c.toUpperCase());
  }
}

const nextWords: Readonly<Record<StepId, string>> = {
  run: "an agent takes the run.",
  gates: "the gates run on the change.",
  review: "the change is reviewed under each lens.",
  ci: "CI on the new commit, then merge when it passes and the reviews approve.",
  merged: "merge when checks pass and the reviews approve.",
  judged: "judging after the merge.",
};

/** What comes after where the ticket is, from its track; null while it is stopped or has nothing left. */
export function nextOf(track: Track): string | null {
  const here = track.steps.findIndex((step) => step.state === "now" || step.state === "bad");
  const at = track.steps[here];
  const after = track.steps[here + 1];
  if (at === undefined || at.state === "bad" || after === undefined) return null;
  return `Next: ${nextWords[after.id]}`;
}

/**
 * The address of the step each run is in: a run's own, or for the reviews that follow one another,
 * the first of them. It needs no gate to be read, so a bar can link to its step before the gates are.
 */
export function stepKeys(runs: readonly Run[]): ReadonlyMap<string, string> {
  const keys = new Map<string, string>();
  let firstOfRound: string | null = null;
  for (const run of runs.filter((r) => !isJudgingKind(r.kind))) {
    if (run.kind !== "review") firstOfRound = null;
    else firstOfRound ??= run.id;
    keys.set(run.id, `step-${run.kind === "review" ? firstOfRound : run.id}`);
  }
  for (const run of runs.filter((r) => isJudgingKind(r.kind))) keys.set(run.id, `step-${run.id}`);
  return keys;
}

/**
 * A ticket's steps in the order they happened: each run as a step, a gate that failed after the
 * run it failed in, the reviews between two runs as one round, then CI, the merge, and the
 * judging and questions that follow it. A value the control plane does not hold is left out of a
 * step and never guessed.
 */
export function historyOf(input: HistoryInput): History {
  const { runs, gates, effort, pullRequest, mergedAt, now } = input;
  const before = runs.filter((run) => !isJudgingKind(run.kind));
  const after = runs.filter((run) => isJudgingKind(run.kind));
  const steps: HistoryStep[] = [];
  const keys = stepKeys(runs);

  let revisions = 0;
  let rounds = 0;
  // Which step each lens's nth completed review is in, so that a finding names the revision after it.
  const roundStep = new Map<string, number>();
  const lensRounds = new Map<string, number>();
  // The last round of its lens that made each fixed finding, to name the revision that came after it.
  const lastMade = new Map<HistoryFinding, number>();
  const revisionAt: { readonly index: number; readonly number: number }[] = [];
  let pushedOnce = false;

  for (let i = 0; i < before.length; i += 1) {
    const run = before[i]!;
    if (run.kind === "review") {
      const group: Run[] = [];
      while (before[i]?.kind === "review") group.push(before[i++]!);
      i -= 1;
      rounds += 1;
      const lenses = group.map((r) => {
        const lens = r.lens ?? "review";
        const round = r.state === "completed" ? (lensRounds.get(lens) ?? 0) + 1 : null;
        if (round !== null) {
          lensRounds.set(lens, round);
          roundStep.set(`${lens}#${round}`, steps.length);
        }
        return { lens, runId: r.id, round, word: runWord(r.state).word, state: r.state };
      });
      const names = lenses.map((l) => l.lens);
      const found = effort === null ? null : lenses.reduce((n, l) => n + (l.round === null ? 0 : (effort.lenses.find((e) => e.lens === l.lens)?.findings.filter((f) => f.rounds.includes(l.round!)).length ?? 0)), 0);
      const reading = lenses.filter((l) => runWord(l.state).tone === "idle" || runWord(l.state).tone === "running");
      const failed = lenses.filter((l) => l.word === "failed" || l.word === "cancelled");
      const facts: string[] = [list(names)];
      if (reading.length > 0) facts.push(`${list(reading.map((l) => l.lens))} ${reading.length === 1 ? "lens" : "lenses"} reading now`);
      else if (failed.length > 0) facts.push(`${list(failed.map((l) => l.lens))} ${failed.length === 1 ? "lens" : "lenses"} did not finish`);
      else if (found !== null) facts.push(found === 0 ? "no findings" : `${found} ${found === 1 ? "finding" : "findings"}`);
      const cost = group.reduce((sum, r) => sum + r.spend.usd, 0);
      if (cost > 0) facts.push(amount("usd", cost));
      steps.push({
        key: keys.get(group[0]!.id) ?? `step-${group[0]!.id}`,
        runIds: group.map((r) => r.id),
        title: `Review, round ${rounds}`,
        why: null,
        facts,
        mark: reading.length > 0 ? "run" : failed.length > 0 ? "bad" : "ok",
        body: {
          kind: "review",
          sentence:
            reading.length > 0
              ? `${group.length - reading.length} of ${group.length} lenses have read the commit; ${list(reading.map((l) => l.lens))} ${reading.length === 1 ? "is" : "are"} still reading.`
              : `${list(names)} read the commit.`,
          lenses: lenses.map((l) => ({ lens: l.lens, runId: l.runId, word: l.word })),
          findings:
            effort === null
              ? null
              : lenses.flatMap((l) =>
                  l.round === null
                    ? []
                    : (effort.lenses.find((e) => e.lens === l.lens)?.findings ?? [])
                        .filter((f) => f.rounds.includes(l.round!))
                        .map((f): HistoryFinding => {
                          const finding: HistoryFinding = {
                            title: f.title,
                            severity: f.severity,
                            blocking: f.blocking,
                            lens: l.lens,
                            place: placeWords(f.location),
                            commentUrl: f.commentUrl,
                            status: f.state === "resolved" ? { kind: "fixed", revision: null } : { kind: "open" },
                          };
                          lastMade.set(finding, Math.max(...f.rounds));
                          return finding;
                        }),
                ),
        },
      });
      continue;
    }

    const gate = gateOf(run, gates.get(run.id) ?? []);
    if (run.kind === "revision") {
      revisions += 1;
      revisionAt.push({ index: steps.length, number: revisions });
    }
    const word = runWord(run.state).word;
    const facts = [durationOf(run, now), costOf(run)].filter((fact): fact is string => fact !== null);
    if (word !== "finished" && word !== "running") facts.unshift(word);
    if (run.kind === "implementation" && run.pushed !== null && pullRequest !== null && !pushedOnce) facts.push(`opened PR #${pullRequest.number}`);
    if (run.pushed !== null) pushedOnce = true;
    steps.push({
      key: `step-${run.id}`,
      runIds: [run.id],
      title: titleOf(run, revisions, word),
      why: triggerWords(run.trigger),
      facts,
      mark: markOf(run.state),
      body: { kind: "run", run, sentence: sentenceOf(run, gate), commit: run.pushed },
    });
    if (gate !== undefined) {
      const next = before.slice(i + 1).find((r) => r.kind !== "review");
      steps.push({
        key: `step-${run.id}-gate`,
        runIds: [],
        title: `Gate failed: ${gate.name}`,
        why: null,
        facts: [run.kind === "implementation" ? "after the implementation" : `after ${titleOf(run, revisions, word).toLowerCase()}`],
        mark: "bad",
        body: { kind: "gate", gate, startsRevision: next?.kind === "revision" && next.trigger?.kind === "gate_failed" },
      });
    }
  }

  if (pullRequest !== null && (pullRequest.checks !== "none" || pullRequest.state === "merged") && before.length > 0) {
    const words = { passing: "checks passing", failing: "checks failing", pending: "checks running", none: "no checks reported" } as const;
    steps.push({
      key: "step-ci",
      runIds: [],
      title: `CI: ${words[pullRequest.checks]}`,
      why: null,
      facts: [],
      mark: pullRequest.checks === "passing" ? "ok" : pullRequest.checks === "failing" ? "bad" : "run",
      body: { kind: "checks", pullRequest, sentence: `The checks on pull request #${pullRequest.number}, as the control plane last recorded them.` },
    });
  }
  if (pullRequest?.state === "merged" || pullRequest?.state === "closed") {
    const merged = pullRequest.state === "merged";
    const when = mergedAt === null ? null : ago(Date.parse(mergedAt), now);
    steps.push({
      key: "step-merged",
      runIds: [],
      title: merged ? "Merged" : "Closed without merging",
      why: null,
      facts: [`PR #${pullRequest.number}`, ...(merged && when !== null ? [when] : [])],
      mark: merged ? "ok" : "bad",
      body: { kind: "merged", pullRequest, sentence: merged ? "The pull request was merged." : "The pull request was closed and its change was not merged." },
    });
  }

  for (const run of after) {
    const word = runWord(run.state).word;
    const facts = [durationOf(run, now), costOf(run)].filter((fact): fact is string => fact !== null);
    if (word !== "finished" && word !== "running") facts.unshift(word);
    steps.push({
      key: `step-${run.id}`,
      runIds: [run.id],
      title: titleOf(run, revisions, word),
      why: null,
      facts,
      mark: markOf(run.state),
      body: { kind: "run", run, sentence: sentenceOf(run, undefined), commit: run.pushed },
    });
  }

  // A fixed finding says which revision came after the round that last made it.
  const named = steps.map((step) => {
    if (step.body.kind !== "review") return step;
    const findings = step.body.findings?.map((finding) => {
      const last = lastMade.get(finding);
      if (finding.status.kind !== "fixed" || last === undefined) return finding;
      const at = roundStep.get(`${finding.lens}#${last}`);
      const revision = at === undefined ? undefined : revisionAt.find((r) => r.index > at);
      return { ...finding, status: { kind: "fixed" as const, revision: revision?.number ?? null } };
    });
    return { ...step, body: { ...step.body, findings: findings ?? null } };
  });

  return { steps: named, next: nextOf(input.track) };
}
