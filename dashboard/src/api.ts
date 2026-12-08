// The dashboard reads the control plane's API, and writes two things: a person's reply to an
// agent's question, and their own device tokens (making one, revoking one). Every request is a
// GET (through `get`) except those POSTs, which are made through `write` alone, each to the one
// address it has, with the CSRF token the API gave for the session. A person's session is the cookie the browser already holds.
//
// What the API answers is checked as it is read: a body that is not the shape promised is an
// error, never a half-built value for a page to trip over. A workload's `reason` is not read
// at all, since it can carry what an agent said. What an agent said is read from its own route,
// and only when a person asks for it.

export class ApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
  }
}

export interface Session {
  readonly login: string;
}

/** What was spent, each unit on its own: dollars and tokens are never added to each other. */
export type Totals = Readonly<Record<string, number>>;

/** A ticket's pull request as the control plane last recorded it, never read from the code host. */
export interface PullRequest {
  readonly number: number;
  /** Where the code host shows it, or null where the address sent is not a web address. */
  readonly url: string | null;
  readonly state: "open" | "merged" | "closed";
  readonly checks: "passing" | "failing" | "pending" | "none";
}

export interface TicketSummary {
  readonly repository: string;
  readonly number: number;
  readonly title: string | null;
  readonly workloads: number;
  readonly settledAt: string | null;
  /** The latest run, or null for an approved ticket that has no run yet. */
  readonly latest: {
    readonly id: string;
    readonly state: string;
    readonly kind: string;
    readonly at: string;
  } | null;
  /** Present while the ticket waits for a run to start: no workload yet, or a queued one. */
  readonly waiting: Waiting | null;
  /** The ticket's pull request, or null when it has none. */
  readonly pullRequest: PullRequest | null;
  /** The ticket's workloads, oldest first: what its track is drawn from. */
  readonly runs: readonly TrackRun[];
  /** What the ticket's runs have cost, in dollars. */
  readonly spendUsd: number;
  /** What the ticket asks of a person, or null when it asks nothing. */
  readonly needs: Needs | null;
  /** Why its waiting work is not being done, when something holds it. */
  readonly held: string | null;
  /** When a person last approved the ticket, or null where the control plane does not hold it. */
  readonly approvedAt: string | null;
  /** When its pull request merged, or null while it has not. */
  readonly mergedAt: string | null;
}

/** What a workload is for, as the control plane names its kinds. */
const workKinds = ["implementation", "revision", "review", "completeness", "gap"] as const;
export type WorkKind = (typeof workKinds)[number];

/** What a judging of a ticket said, as the control plane keeps it. */
const verdictWords = ["met", "owed", "not_met", "cannot_judge"] as const;
export type JudgingVerdict = (typeof verdictWords)[number];

const findingSources = ["before the push", "review"] as const;
/** Where a finding was made: before the push, or in a review of the pushed change. */
export type FindingSource = (typeof findingSources)[number];

const findingOutcomes = ["fixed", "rejected"] as const;
/** What a later reading said of a finding. */
export type FindingOutcome = (typeof findingOutcomes)[number];

const actionVerdicts = ["serves", "side_effect", "unknown"] as const;
/** What the action judge said of one call: it serves the ticket, it is a side effect, or it could not tell. */
export type ActionVerdict = (typeof actionVerdicts)[number];

const labelKinds = ["finding", "requirement_verdict", "skill_followed", "action_judged", "lens_approval"] as const;
/** What a person may label: a finding a lens raised, a requirement a verdict judged, whether a skill was followed, whether a call served the ticket, or whether a lens was right to approve a change. */
export type LabelKind = (typeof labelKinds)[number];

const calls = ["pass", "fail"] as const;
/** A call on something a judge said: it passes, or it fails. */
export type Call = (typeof calls)[number];

/** One thing a model judge said, offered to a person to say whether it was right. */
export interface LabelItem {
  readonly kind: LabelKind;
  readonly id: string;
  /** The lens, or `completeness`, or the skill judgement, that said it. */
  readonly judge: string;
  readonly judgeCall: Call;
  readonly repository: string;
  readonly ticket: number;
  readonly model: string | null;
  readonly version: string | null;
  readonly summary: string;
  readonly details: readonly { readonly label: string; readonly text: string }[];
}

/** The next thing to label, with how many are labelled and how many are left. */
export interface LabelQueue {
  readonly item: LabelItem | null;
  readonly labelled: number;
  readonly remaining: number;
}

/** How a judge's calls compare with a person's, over a sample of the stated size. Shares are of the sample; null where there is no sample. */
export interface Agreement {
  readonly n: number;
  readonly agreement: number | null;
  readonly falsePass: number | null;
  readonly falseFail: number | null;
  /** Whether the sample is as large as the setting asks for. */
  readonly enough: boolean;
  readonly belowThreshold: boolean;
}

/** One judge's figures, again for each model and release, and how often the same input was judged differently. */
export interface JudgeCalibration extends Agreement {
  readonly judge: string;
  readonly byVersion: readonly (Agreement & { readonly model: string | null; readonly version: string | null })[];
  readonly flip: { readonly inputs: number; readonly flipped: number; readonly rate: number | null };
}

/** Every judge's calibration, and the thresholds that flag one. */
export interface Calibration {
  readonly judges: readonly JudgeCalibration[];
  readonly minAgreement: number;
  readonly minSample: number;
}

/** A run not yet given, as the queue lists it. */
export interface QueueEntry {
  readonly id: string;
  readonly repository: string;
  readonly ticket: number;
  readonly title: string | null;
  readonly kind: WorkKind;
  readonly lens: string | null;
  readonly createdAt: string;
  readonly dueAt: string | null;
  readonly pinned: boolean;
  readonly waitsFor: string;
}

/** Where a person moves a waiting run: to either end, or by some places. */
export type Move =
  | { readonly kind: "top" }
  | { readonly kind: "bottom" }
  | { readonly kind: "up"; readonly by: number }
  | { readonly kind: "down"; readonly by: number };

/** A move as the control plane takes it. */
function moveOnTheWire(move: Move): Readonly<Record<string, unknown>> {
  switch (move.kind) {
    case "top":
    case "bottom":
      return { to: move.kind };
    case "up":
      return { up: move.by };
    case "down":
      return { down: move.by };
  }
}

/** The tickets that count against the limit on open ones, and the limit now. */
export interface Schedule {
  readonly open: number;
  readonly limit: number;
  readonly inFlight: number;
  readonly needsYou: number;
}

/** One workload of a ticket, as far as the track needs to know it. */
export interface TrackRun {
  readonly kind: string;
  readonly state: string;
  /** The lens of a review, or null for any other workload. */
  readonly lens: string | null;
  readonly at: string;
  /** The gate a failed run stopped at, or null when it stopped at none. */
  readonly failedGate: string | null;
  /** What a judging said, or null for a run that is not one or has not said. */
  readonly verdict: JudgingVerdict | null;
}

/** What a ticket needs from a person: its question, or the step its runs failed at. */
export type Needs =
  | { readonly kind: "question"; readonly text: string }
  | { readonly kind: "failure"; readonly step: string; readonly runs: number; readonly reason: string | null }
  | { readonly kind: "verdict"; readonly verdict: JudgingVerdict; readonly holding: readonly string[] }
  | { readonly kind: "cancelled" };

/** A ticket waiting for work to start. `since` is null where the control plane does not hold the time. */
export interface Waiting {
  readonly since: string | null;
  readonly approvedBy: string | null;
  /** True for a queued workload that no worker has claimed, as no executor of its approver is connected. */
  readonly noWorker: boolean;
}

/** Why a revision was started: what it was told when it was made. `unknown` is a revision kept before that was recorded. */
export type Trigger =
  | { readonly kind: "gate_failed"; readonly gate: string }
  | { readonly kind: "review_blocked"; readonly lens: string; readonly findings: number }
  | { readonly kind: "checks_failed"; readonly checks: readonly string[] }
  | { readonly kind: "base_moved" }
  | { readonly kind: "unknown" };

/** What one run spent. Dollars are not split by kind of token, because the ledger holds no such figure. */
export interface RunSpend {
  readonly usd: number;
  readonly tokens: number;
  readonly tokensByKind: {
    readonly input: number;
    readonly output: number;
    readonly cacheCreation: number;
    readonly cacheRead: number;
  };
  /** True while the run goes on, in which case the figures are what it has spent so far. */
  readonly running: boolean;
}

/** What ran a run's agent: the control plane that made the run and the executor that ran it. A part the run was kept without is not known, and is never filled in from what is set today. */
export interface Provenance {
  readonly controlPlane:
    | { readonly known: false }
    | {
        readonly known: true;
        readonly commit: string | null;
        /** When the commit it was built from was made, or null where that is not recorded. */
        readonly commitTime: string | null;
        readonly athenaeumRef: string | null;
      };
  readonly executor:
    | { readonly known: false }
    | {
        readonly known: true;
        /** The Athenaeum release the executor was built with, as its tag. */
        readonly athenaeumTag: string | null;
        readonly athenaeumCommit: string | null;
        /** The commit the executor was built from. */
        readonly commit: string | null;
        /** When the commit it was built from was made, or null where that is not recorded. */
        readonly commitTime: string | null;
        /** The name of each skill the run loaded. Empty both for a run that used none and for one kept before skills were recorded. */
        readonly skills: readonly string[];
        readonly lenses: readonly string[];
        /** The page of the Athenaeum release the executor was built with, or null when the release is not known. */
        readonly releaseUrl: string | null;
        /** Each skill the run was given, with its hash, how the agent came to have it and where its text is. */
        readonly skillFiles: readonly SkillFile[];
      };
}

const skillUses = ["loaded", "offered", "given"] as const;
/** How the agent came to have a skill: it loaded it, was offered it, or was given it. */
export type SkillUse = (typeof skillUses)[number];

/** A skill of a run: its name, the hash of its text, how it was used, and the page of its text at the release the run was built with. */
export interface SkillFile {
  readonly name: string;
  readonly sha256: string | null;
  readonly use: SkillUse | null;
  readonly url: string | null;
  /** What a model judged of whether the run followed the skill, a reading to be checked; null where the run was not judged. */
  readonly judgement: SkillJudgement | null;
}

const skillVerdicts = ["followed", "not_followed", "unknown"] as const;
/** Whether a skill was followed, as the judge said. */
export type SkillVerdict = (typeof skillVerdicts)[number];

/** The judge's word on one skill of a run, with the quotation of the run it rests on. */
export interface SkillJudgement {
  readonly verdict: SkillVerdict;
  readonly evidence: string | null;
}

/** The branch a run pushed, and where the code host shows it. */
export interface Branch {
  readonly name: string;
  readonly url: string | null;
}

/** The commit a run put on its branch, and where the code host shows it. */
export interface Pushed {
  readonly sha: string;
  readonly url: string | null;
}

export interface Run {
  readonly id: string;
  readonly kind: string;
  readonly state: string;
  readonly approvedBy: string | null;
  readonly createdAt: string;
  readonly startedAt: string | null;
  readonly finishedAt: string | null;
  /** The lens of a review run, when the control plane says it. */
  readonly lens?: string | null;
  /** The hash of the ticket text the run was given, when its record keeps one. */
  readonly ticketText?: string | null;
  /** What a judging said, when the control plane says it. */
  readonly verdict?: JudgingVerdict | null;
  /** Why a revision started, or null for a run that is not a revision. */
  readonly trigger: Trigger | null;
  /** The commit the run pushed, or null for a run that pushed none. */
  readonly pushed: Pushed | null;
  /** The branch the run pushed, and where the code host shows it, or null for a run that pushed none. */
  readonly branch: Branch | null;
  /** The gate the run stopped at, or null when it stopped at none. */
  readonly failedGate: string | null;
  /** The name of the device that ran it, or null when no worker is recorded for it. */
  readonly worker: string | null;
  /** What the run did, in one sentence the control plane says from its record, or null for a run that has not finished. Never what the agent wrote. */
  readonly did: string | null;
  readonly spend: RunSpend;
  /** What ran it. */
  readonly provenance: Provenance;
}

/** One run, as the run's page shows it. Its `reason` is not here: see the note at the top. */
export interface RunDetail {
  readonly id: string;
  readonly repository: string;
  readonly ticket: number;
  readonly kind: string;
  readonly state: string;
  readonly startedAt: string | null;
  readonly finishedAt: string | null;
  /** What the run did, in one sentence, or null for a run that has not finished. */
  readonly did: string | null;
  /** The branch the run pushed, and where the code host shows it, or null for a run that pushed none. */
  readonly branch: Branch | null;
  /** The gate the run stopped at, or null when it stopped at none. */
  readonly failedGate: string | null;
  /** How large the agent's context grew and how it was served, or null where the run's record has none: unknown, never a run that used none. */
  readonly contextUse: ContextUse | null;
  /** What was asked of the run and refused it, in order. Empty for a run that had nothing refused. */
  readonly refused: readonly Refusal[];
  /** What the action judge said of each call that could change or reach something, in order. Empty for a run that was not asked. */
  readonly actionJudgements: readonly ActionJudgement[];
}

/** One call of a run, as the action judge read it before the push. A model's reading, never a fact. */
export interface ActionJudgement {
  readonly index: number;
  /** `shell`, `write`, `fetch`, `search`, `subagent` or `other`. */
  readonly kind: string;
  /** The call, cut to 300 characters, with secrets taken out. */
  readonly call: string;
  readonly verdict: ActionVerdict;
  /** A quotation of the call that supports the verdict, or null where the verdict is unknown. */
  readonly evidence: string | null;
  readonly reason: string | null;
}

/** One action the guardrails refused, and the layer that refused it. */
export interface Refusal {
  readonly layer: string;
  readonly what: string;
  readonly why: string;
}

/** What a run's model requests read as context, as its record says. */
export interface ContextUse {
  readonly requests: number;
  /** The largest single request's input, cache tokens included. */
  readonly peakInputTokens: number;
  readonly inputTokens: number;
  readonly cacheCreationTokens: number;
  readonly cacheReadTokens: number;
  /** Cache-read tokens as a share of all input, from 0 to 1, or null where no input was reported. */
  readonly cacheReadShare: number | null;
  /** How many times the runtime said it compacted the conversation. Zero is none reported. */
  readonly compactions: number;
}

export interface TicketDetail {
  readonly repository: string;
  readonly number: number;
  readonly title: string | null;
  readonly url: string | null;
  /** The ticket's pull request, or null when it has none. */
  readonly pullRequest: PullRequest | null;
  /** When a person last approved the ticket, or null where the control plane does not hold it. */
  readonly approvedAt: string | null;
  /** When its pull request merged, or null while it has not. */
  readonly mergedAt: string | null;
  /** What the ticket asks of a person, as its row on the board says it, or null when it asks nothing. */
  readonly needs: Needs | null;
  readonly workloads: readonly Run[];
  readonly spend: {
    readonly totals: Totals;
    readonly byKind: Readonly<Record<string, Totals>>;
    readonly workloads: number;
  };
}

export interface SpendDay {
  readonly day: string;
  readonly totals: Totals;
}

/** One day of what every repository spent: in all, by repository and by kind of step, with how many runs ended on it. */
export interface OverviewDay {
  /** The UTC date the ledger keeps the spend under: "2026-11-20". */
  readonly day: string;
  readonly totals: Totals;
  readonly byRepository: Readonly<Record<string, Totals>>;
  /** By the ledger's own kinds of step: implementation, review, revision, completeness and gap. */
  readonly byKind: Readonly<Record<string, Totals>>;
  readonly runsFinished: number;
}

/** What every repository spent over some days, newest day first as the API gives them; only the days that have spend are there. */
export interface SpendOverview {
  readonly days: readonly OverviewDay[];
  /** The same over the whole window: by repository, by kind of step, and in all. */
  readonly repositories: Readonly<Record<string, Totals>>;
  readonly byKind: Readonly<Record<string, Totals>>;
  readonly totals: Totals;
}

/**
 * What the tickets whose pull request merged in a window spent, as the control plane worked it out
 * from the ledger: each counted once, `known` of the `merged` having a dollar spend, and the
 * figures of those; null when none has one.
 */
export interface MergedTickets {
  readonly days: number;
  readonly merged: number;
  readonly known: number;
  readonly usd: { readonly total: number; readonly mean: number; readonly median: number } | null;
}

/** What a measure came to for the tickets it is known for, and how many it is not known for. */
export interface Stat {
  readonly known: number;
  readonly unknown: number;
  readonly mean: number | null;
  readonly median: number | null;
}

/** How the tickets of a group came out of the judgement after their pull request merged. */
export interface PostMerge {
  readonly met: number;
  readonly notMet: number;
  readonly owed: number;
  readonly other: number;
  readonly unjudged: number;
  /** Met over every judgement made, or null when none was. */
  readonly rate: number | null;
}

export interface OutcomeRow {
  readonly name: string;
  /** The sample: how many tickets are in the group. */
  readonly tickets: number;
  readonly delivery: {
    readonly delivered: number;
    readonly notDelivered: number;
    readonly open: number;
    /** Delivered over what was decided, or null when nothing was. */
    readonly rate: number | null;
  };
  readonly reviewRounds: Stat;
  readonly rework: Stat;
  readonly costUsd: Stat;
  readonly hoursToMerge: Stat;
  readonly postMerge: PostMerge;
  readonly changeSizes: Readonly<Record<ChangeSize, number>>;
  readonly ticketSizes: Readonly<Record<TicketSize, number>>;
  /** What was fixed after the merge: not measured yet, so always null. */
  readonly laterFixes: null;
}

export const OUTCOME_GROUPS = ["skill", "lens", "release", "model"] as const;
export type OutcomeGroup = (typeof OUTCOME_GROUPS)[number];
export const CHANGE_SIZES = ["small", "medium", "large", "unknown"] as const;
export type ChangeSize = (typeof CHANGE_SIZES)[number];
export const TICKET_SIZES = ["small", "medium", "large", "epic", "unknown"] as const;
export type TicketSize = (typeof TICKET_SIZES)[number];

/** What the bands of a size are, in words the control plane gives, so that the page states what it was told. */
export interface Bands {
  readonly change: Readonly<Record<string, string>>;
  readonly ticket: Readonly<Record<string, string>>;
}

export interface OutcomeReport {
  readonly group: OutcomeGroup;
  readonly days: number;
  /** The distinct tickets in the report: a ticket is under each skill, lens or model it had, so the groups may add up to more. */
  readonly tickets: number;
  readonly changeSize: ChangeSize | null;
  readonly ticketSize: TicketSize | null;
  readonly bands: Bands;
  readonly all: OutcomeRow;
  readonly groups: readonly OutcomeRow[];
  /** Where what was fixed after a merge goes: its status says it is not measured. */
  readonly laterFixes: string;
}

/** What a report is narrowed to, so that like is compared with like. */
export interface OutcomeFilters {
  readonly changeSize: ChangeSize | null;
  readonly ticketSize: TicketSize | null;
}

/** One gate a run ran: what it was and what it came to, with the last lines it printed. */
export interface Gate {
  readonly name: string;
  readonly outcome: string | null;
  readonly reason: string | null;
  readonly ciCheck: string | null;
  readonly durationMs: number | null;
  readonly exitCode: number | null;
  /** The last lines the gate printed, which can hold private paths: it is read only behind the login. */
  readonly output: string | null;
  /** How many lines came before `output` and were left out. */
  readonly omittedLines: number;
}

/** One finding a lens made, and what is known of it. The text is the lens's own words. */
export interface Finding {
  readonly workload: string;
  /** Names it among the workload's findings, for a mark. */
  readonly key: string;
  readonly source: FindingSource;
  readonly lens: string;
  readonly round: number;
  readonly title: string;
  readonly severity: string | null;
  readonly location: string | null;
  readonly evidence: string | null;
  readonly revision: string | null;
  /** What a later reading said of it; null where none has. */
  readonly outcome: FindingOutcome | null;
  readonly saidBy: string | null;
  /** A person's word that it was wrong. */
  readonly wrong: { readonly by: string; readonly at: string } | null;
}

/** What prompted a verdict: the merge of a pull request, the schedule, a person approving again, the tickets under an epic being judged, or nothing the control plane recorded. */
export type VerdictTrigger =
  | { readonly kind: "merged"; readonly pullRequest: string | null }
  | { readonly kind: "scheduled" }
  | { readonly kind: "reapproved" }
  | { readonly kind: "rolled_up" }
  | { readonly kind: "unknown" };

const requirementChanges = ["newly_met", "newly_unmet", "unchanged_met", "unchanged_unmet", "new", "removed"] as const;
/** What changed in one requirement since the verdict before. */
export type RequirementChange = (typeof requirementChanges)[number];

/** One requirement of a verdict. The text, evidence and gap are the agent's words. */
export interface Requirement {
  readonly status: string;
  readonly text: string | null;
  readonly evidenceKind: string | null;
  readonly evidence: string | null;
  /** What was missing, or what is to be done, when the requirement is not met. */
  readonly gap: string | null;
  /** Who or what settles it: the evidence, a person, the passing of time. */
  readonly settledBy: string | null;
}

/** One thing a verdict says cannot be settled yet, as the agent wrote it. */
export interface OwedItem {
  readonly what: string;
  /** The command that produces the evidence. */
  readonly run: string | null;
  /** The condition under which it can be run. */
  readonly when: string | null;
  /** The threshold that decides it. */
  readonly settledBy: string | null;
  /** How the evidence comes: `arrives` of itself, or `needs_action` by someone doing something; null for an item judged before that was recorded. */
  readonly arrival: string | null;
  /** For an item that needs an action: what is to be done, and who does it. */
  readonly actionDo: string | null;
  readonly actionWho: string | null;
}

/** One completeness verdict of a ticket, as given. The requirements are the agent's words. */
export interface Verdict {
  readonly workload: string;
  readonly at: string | null;
  readonly verdict: string;
  readonly trigger: VerdictTrigger;
  /** What changed in each requirement since the verdict before, or null for the first. */
  readonly changes: readonly { readonly text: string; readonly change: RequirementChange }[] | null;
  readonly requirements: readonly Requirement[];
  /** What the verdict says is owed: empty for a verdict that owes nothing, or was kept without the list. */
  readonly owed: readonly OwedItem[];
}

/** Where a finding is: a file, and the line when the lens gave one. */
export interface Place {
  readonly path: string;
  readonly line: number | null;
}

/** One finding a lens made, and whether the lens still makes it. */
export interface LensFinding {
  readonly title: string;
  readonly severity: string | null;
  readonly blocking: boolean;
  readonly state: "resolved" | "remaining";
  readonly location: Place | null;
  readonly evidence: string | null;
  /** What the lens asked to be changed. */
  readonly revision: string | null;
  /** The round of this lens's reviews that first raised it, counted from 1. */
  readonly raisedRound: number;
  /** Every round of this lens's reviews that made it. */
  readonly rounds: readonly number[];
  /** The round that no longer made it, or null while it is still there. */
  readonly fixedRound: number | null;
  /** The comment on the pull request that the review was posted as, or null when it was not posted. */
  readonly commentUrl: string | null;
}

/** What a ticket's reviewing came to under one lens. */
export interface LensEffort {
  readonly lens: string;
  readonly reviews: number;
  readonly found: number;
  readonly resolved: number;
  readonly remaining: number;
  readonly findings: readonly LensFinding[];
}

/** How much reviewing a ticket needed. */
export interface ReviewEffort {
  readonly localRounds: number;
  readonly reviews: number;
  readonly revisions: number;
  readonly lenses: readonly LensEffort[];
}

/** A run's question, waiting for a person to answer it. */
export interface Question {
  readonly workload: string;
  readonly repository: string;
  readonly ticket: number;
  readonly title: string | null;
  readonly question: string;
  readonly askedAt: string | null;
  /** What a person already answered to this same question on this ticket, or null. */
  readonly earlierAnswer: string | null;
  /** The requirement of the ticket the question is about, as the agent wrote it, or null when it named none. */
  readonly about: string | null;
  /** The answer the agent recommends, or null when it gave none. */
  readonly recommended: string | null;
}

/**
 * What a reply did. `commented` and `approved` are what was made on the ticket, as the person;
 * `error` is the API's own wording for what was not, and is null when both were.
 */
export interface ReplyResult {
  readonly commented: boolean;
  readonly approved: boolean;
  readonly error: string | null;
}

/** What a revision says of one finding it was started by: what it changed and what shows it, or why it cannot. */
export interface FindingAccount {
  readonly finding: string;
  readonly changed: string;
  readonly evidence: string;
  readonly cannot: string;
}

/** What an agent wrote in one run: its last message, the question it stopped to ask, what stopped it and what it says of each finding. */
export interface AgentText {
  readonly account: string | null;
  readonly question: string | null;
  readonly diagnosis: string | null;
  readonly findings: readonly FindingAccount[];
}

/** One of a person's device tokens. The token itself is never here: it is shown once, on making. */
export interface DeviceToken {
  readonly id: string;
  readonly name: string;
  readonly createdAt: string;
  readonly lastSeenAt: string | null;
  readonly revokedAt: string | null;
  /** Whether a worker with this token is connected now. */
  readonly connected: boolean;
  /** How many workloads this worker holds a lease on now. */
  readonly running: number;
  /** How many workloads this worker has said it may run at once. */
  readonly slots: number;
}

/** What cancelling a run did: it ended at once (it had not been taken), or its worker was asked to stop it and it ends cancelled when the worker says so. */
export interface Cancelled {
  readonly state: "cancelled" | "cancelling";
}

/** A device token just made. `secret` is the only time it can be read. */
export interface IssuedToken {
  readonly token: DeviceToken;
  readonly secret: string;
}

/** What a write to a device token did: its value, or the reason it was not done. */
export type Written<T> =
  | { readonly ok: true; readonly value: T }
  | { readonly ok: false; readonly error: string };

/** One ticket an indicator points at, and why. */
export interface SloTicket {
  readonly repository: string;
  readonly number: number;
  readonly why: string;
}

/** What an objective allows of the bad thing over the window, and how much of it is used. */
export interface SloBudget {
  readonly allowed: number;
  readonly used: number;
  readonly remaining: number;
  /** One while untouched, zero once spent, below zero once burnt. */
  readonly remainingShare: number;
  readonly unit: string;
}

export type SloStatus = "ok" | "burnt" | "unknown";

/** One service-level indicator over the window: what it measures, its objective, and where its budget stands. */
export interface SloIndicator {
  readonly key: string;
  readonly name: string;
  readonly measures: string;
  readonly objective: string;
  readonly cannotKnow: string;
  readonly status: SloStatus;
  /** Why no figure is shown, or null when there is one. */
  readonly unknown: string | null;
  readonly value: number | null;
  readonly sample: number;
  readonly sampleUnit: string;
  readonly budget: SloBudget | null;
  readonly lookAt: readonly string[];
  readonly tickets: readonly SloTicket[];
  /** Worker seconds wasted, by cause, for the indicator that divides by cause; null for any other. */
  readonly causes: Totals | null;
}

/** What a span says of itself: a text, a number, a flag or a list of them. */
export type TraceValue = string | number | boolean | readonly (string | number)[];

/** One span of a ticket's trace, with the spans it caused or contains under it. */
export interface TraceSpan {
  readonly id: string;
  readonly parentId: string | null;
  readonly name: string;
  /** `ticket`, `approval`, `run`, `step`, `gate`, `push`, `pull_request` or `settle`. */
  readonly kind: string;
  readonly start: string;
  readonly end: string;
  readonly status: string;
  readonly statusMessage: string | null;
  readonly attributes: Readonly<Record<string, TraceValue>>;
  readonly children: readonly TraceSpan[];
}

/** A span a diagnosis rests on. */
export interface Cite {
  readonly id: string;
  readonly name: string;
}

/** Where a ticket stands, said by a table of rules from its trace, with the spans each rests on. */
export interface Diagnosis {
  readonly category: string;
  readonly rule: number | null;
  readonly said: string;
  readonly cites: readonly Cite[];
}

/** A ticket's whole life as one tree, built from what the control plane keeps, and what it keeps no record of. */
export interface TicketTrace {
  readonly traceId: string;
  readonly root: TraceSpan;
  readonly notRecorded: readonly string[];
  readonly diagnosis: Diagnosis;
}

/** One field two attempts recorded, as lines for each. */
export interface DiffRow {
  readonly field: string;
  readonly label: string;
  readonly a: readonly string[];
  readonly b: readonly string[];
}

/** What two attempts of a ticket recorded differently, and what the same. */
export interface AttemptDiff {
  readonly a: { readonly id: string; readonly kind: string; readonly state: string };
  readonly b: { readonly id: string; readonly kind: string; readonly state: string };
  readonly differences: readonly DiffRow[];
  readonly same: readonly { readonly field: string; readonly label: string }[];
}

/** A condition of the control plane that is true now, and where to read what to do about it. */
export interface Alert {
  readonly key: string;
  readonly name: string;
  /** What was seen, in words. */
  readonly detail: string;
  /** Where the runbook is, from the repository's root. */
  readonly runbook: string;
}

export interface SloReport {
  readonly from: string;
  readonly to: string;
  readonly windowDays: number;
  readonly minSample: number;
  readonly indicators: readonly SloIndicator[];
}

/** What the model says `slots` slots would do, as of now. A figure it has no records for is null. */
export interface FleetPrediction {
  readonly slots: number;
  readonly limit: number;
  readonly arrivalsPerDay: number;
  readonly admittedPerDay: number;
  readonly capacityPerDay: number;
  readonly runsPerDay: number;
  readonly busySlots: number;
  readonly runSeconds: number;
  readonly utilisation: number;
  readonly stable: boolean;
  readonly backlogGrowthPerDay: number;
  readonly meanWaitSeconds: number | null;
  readonly costPerDay: number | null;
  readonly ticketsPerDay: number | null;
  readonly costPerTicket: number | null;
  /** More slots than the records show runs sharing the machine, so what sharing costs is carried past what was seen. */
  readonly extrapolated: boolean;
}

/** One thing that may stop more being done, with the figure behind it. A ceiling is runs a day; null for what is not a ceiling or is not known. */
export interface FleetConstraint {
  readonly name: string;
  readonly ceiling: number | null;
  readonly figure: string;
}

export interface FleetConstraints {
  readonly all: readonly FleetConstraint[];
  readonly binds: string | null;
  readonly next: string | null;
  readonly budgetBinds: boolean;
}

/** What the model took from the records. */
export interface FleetFacts {
  readonly runs: number;
  readonly arrivalsPerDay: number;
  readonly baseSeconds: number;
  readonly meanSeconds: number;
  readonly slowdown: number;
  readonly slowdownMeasured: boolean;
  readonly slowdownWhy: string;
  readonly failureShare: number;
  readonly wastedShare: number;
  readonly usdPerRun: number | null;
  readonly runsPerTicket: number | null;
  readonly cycleDays: number | null;
  readonly deliveredTickets: number;
  readonly busySlots: number;
}

/** Why nothing is predicted: how many records there were, and how many it needs. */
export interface FleetRefusal {
  readonly reason: string;
  readonly sample: number;
  readonly needed: number;
}

/** What was predicted of a figure, what happened, and the error as a share of what happened; null where either is not known. */
export interface FleetError {
  readonly predicted: number | null;
  readonly actual: number | null;
  readonly error: number | null;
}

export interface FleetCut {
  readonly cut: string;
  readonly ends: string;
  readonly slots: number;
  readonly refused: FleetRefusal | null;
  readonly runsPerDay: FleetError | null;
  readonly costPerDay: FleetError | null;
  readonly ticketsPerDay: FleetError | null;
  readonly meanWaitSeconds: FleetError | null;
}

export interface FleetBacktest {
  readonly cuts: readonly FleetCut[];
  readonly meanAbsError: number | null;
  readonly measured: number;
}

export interface FleetReport {
  readonly to: string;
  readonly slots: number;
  readonly limit: number;
  readonly windowDays: number;
  readonly horizonDays: number;
  readonly minRuns: number;
  readonly observed: { readonly days: number; readonly runs: number; readonly arrivals: number; readonly deliveredTickets: number };
  readonly prediction: FleetPrediction | null;
  readonly refused: FleetRefusal | null;
  readonly model: FleetFacts | null;
  readonly constraints: FleetConstraints | null;
  readonly backtest: FleetBacktest;
}

export interface Client {
  /** Who is signed in, or null when nobody is. Any other failure raises. */
  session(): Promise<Session | null>;
  /** The tickets that have had runs, the most recently active first. */
  tickets(): Promise<readonly TicketSummary[]>;
  schedule(): Promise<Schedule>;
  /** The service levels over this many days ending now, or over the control plane's own window when null. */
  slo(days: number | null): Promise<SloReport>;
  /** The alerts that are true now. */
  alerts(): Promise<readonly Alert[]>;
  /** The ticket's whole life as a trace, with a diagnosis of where it stands. */
  trace(repository: string, number: number): Promise<TicketTrace>;
  /** What two runs of a ticket recorded differently, by their ids. */
  attemptDiff(repository: string, number: number, a: string, b: string): Promise<AttemptDiff>;
  /** What this many slots would do, predicted from the records and checked against what happened; the connected slots when null. */
  fleet(slots: number | null): Promise<FleetReport>;
  queue(): Promise<readonly QueueEntry[]>;
  /** Move a waiting run. A refusal is an answer, not an error. */
  move(workloadId: string, to: Move): Promise<Written<null>>;
  /** One run, or null when there is none by that id. */
  workload(id: string): Promise<RunDetail | null>;
  /** One ticket, or null when it has had no run. */
  ticket(repository: string, number: number): Promise<TicketDetail | null>;
  /** What a repository spent on each of the last days, newest first. */
  spendDays(repository: string, days: number): Promise<readonly SpendDay[]>;
  /** What every repository spent over the last days, by day, repository and kind of step, in one answer. */
  spendOverview(days: number): Promise<SpendOverview>;
  /** What the tickets that merged in the last `days` days spent, from the ledger. */
  mergedTickets(days: number): Promise<MergedTickets>;
  /** How work came out, grouped by skill, lens, release or model, for the tickets first run in the last days. */
  outcomes(group: OutcomeGroup, days: number, filters: OutcomeFilters): Promise<OutcomeReport>;
  /** The question waiting for a person on a ticket, or null when none is. */
  question(repository: string, number: number): Promise<Question | null>;
  /** Every question waiting for a person, on any ticket. */
  questions(): Promise<readonly Question[]>;
  /** Answer a ticket's question as the signed-in person. Never raises for a refusal. */
  reply(repository: string, number: number, body: string): Promise<ReplyResult>;
  /** What the agent said in one run. It is asked for only when a person asks to read it. */
  agentText(workloadId: string): Promise<AgentText>;
  /** The gates a run ran, in the order the run kept them. */
  gates(workloadId: string): Promise<readonly Gate[]>;
  /** Every completeness verdict a ticket has had, oldest first. */
  verdicts(repository: string, number: number): Promise<readonly Verdict[]>;
  /** How much reviewing a ticket needed. */
  reviewEffort(repository: string, number: number): Promise<ReviewEffort>;
  /** Every finding the lenses made on a ticket, with whether a person marked it wrong. */
  findings(repository: string, number: number): Promise<readonly Finding[]>;
  /** Cancel a queued or running run, as the signed-in person. Never raises for a refusal. */
  cancel(workloadId: string): Promise<Written<Cancelled>>;
  /** The next thing a model judge said that nobody has labelled, for a repository or for all. */
  labelQueue(repository: string | null): Promise<LabelQueue>;
  /** Say whether what a judge said was right, as the signed-in person. Never raises for a refusal. */
  label(kind: LabelKind, id: string, call: Call): Promise<Written<null>>;
  /** How far each judge agrees with a person's labels, for a repository or for all. */
  calibration(repository: string | null): Promise<Calibration>;
  /** Say a finding was wrong, or take that back. Never raises for a refusal. */
  markFinding(workload: string, key: string, wrong: boolean): Promise<Written<null>>;
  /** The signed-in person's device tokens, newest first as the API gives them. */
  deviceTokens(): Promise<readonly DeviceToken[]>;
  /** Make a device token. Never raises for a refusal. */
  makeDeviceToken(name: string): Promise<Written<IssuedToken>>;
  /** Revoke one of the person's device tokens. Never raises for a refusal. */
  revokeDeviceToken(id: string): Promise<Written<null>>;
}

type Fetcher = typeof fetch;

export function createClient(fetcher: Fetcher = (...args) => fetch(...args)): Client {
  async function get(path: string): Promise<Response> {
    return fetcher(path, { method: "GET", credentials: "same-origin" });
  }

  async function read<T>(path: string, parse: (body: unknown) => T): Promise<T> {
    const response = await get(path);
    if (!response.ok) throw new ApiError(response.status, response.statusText);
    return parse(await response.json());
  }

  /** `read`, where an answer of the status `none` says there is nothing there and is `null`, not an error. */
  async function readOrNone<T>(path: string, none: number, parse: (body: unknown) => T): Promise<T | null> {
    const response = await get(path);
    if (response.status === none) return null;
    if (!response.ok) throw new ApiError(response.status, response.statusText);
    return parse(await response.json());
  }

  const allQuestions = () => read("/api/questions", parseQuestions);

  return {
    session: () => readOrNone("/api/session", 401, parseSession),

    tickets: () => read("/api/tickets?limit=200", parseTickets),
    queue: () => read("/api/queue", parseQueue),
    findings: (repository, number) => read(`/api/tickets/${repository}/${number}/findings`, parseFindings),
    labelQueue: (repository) => read(`/api/labels/queue${repositoryQuery(repository)}`, parseLabelQueue),
    label: (kind, id, call) => write("/api/labels", { kind, id, call }, () => null),
    calibration: (repository) => read(`/api/calibration${repositoryQuery(repository)}`, parseCalibration),
    markFinding: (workload, key, wrong) => write("/api/findings/mark", { workload, key, wrong }, () => null),
    cancel: (workloadId) =>
      write(`/api/workloads/${encodeURIComponent(workloadId)}/cancel`, {}, (body) => ({ state: oneOf(fields(body)["state"], ["cancelled", "cancelling"] as const) })),
    move: (workloadId, to) => write(`/api/workloads/${encodeURIComponent(workloadId)}/move`, moveOnTheWire(to), () => null),
    schedule: () => read("/api/schedule", parseSchedule),
    slo: (days) => read(days === null ? "/api/slo" : `/api/slo?days=${days}`, parseSlo),
    alerts: () => read("/api/alerts", parseAlerts),
    trace: (repository, number) => read(`/api/tickets/${repository}/${number}/trace`, parseTrace),
    attemptDiff: (repository, number, a, b) =>
      read(`/api/tickets/${repository}/${number}/attempts/diff?a=${encodeURIComponent(a)}&b=${encodeURIComponent(b)}`, parseAttemptDiff),
    fleet: (slots) => read(slots === null ? "/api/fleet" : `/api/fleet?slots=${slots}`, parseFleet),

    workload: (id) => readOrNone(`/api/workloads/${encodeURIComponent(id)}`, 404, parseRun),
    ticket: (repository, number) => readOrNone(`/api/tickets/${repository}/${number}`, 404, parseTicket),

    spendDays: (repository, days) =>
      read(`/api/spend/days?repository=${encodeURIComponent(repository)}&days=${days}`, parseDays),

    spendOverview: (days) => read(`/api/spend/overview?days=${days}`, parseOverview),
    mergedTickets: (days) => read(`/api/spend/merged?days=${days}`, parseMergedTickets),

    outcomes: (group, days, filters) => {
      const asked = new URLSearchParams({ group, days: String(days) });
      if (filters.changeSize !== null) asked.set("change_size", filters.changeSize);
      if (filters.ticketSize !== null) asked.set("ticket_size", filters.ticketSize);
      return read(`/api/outcomes?${asked.toString()}`, parseOutcomes);
    },

    questions: allQuestions,

    async question(repository, number) {
      const waiting = await allQuestions();
      return waiting.find((q) => q.repository === repository && q.ticket === number) ?? null;
    },

    async reply(repository, number, body) {
      const token = await csrfToken();
      if (token === null) {
        return unsent("Your session cannot make this reply: sign in again.");
      }
      const response = await fetcher(`/api/tickets/${repository}/${number}/reply`, {
        method: "POST",
        credentials: "same-origin",
        headers: { "content-type": "application/json", "x-csrf-token": token },
        body: JSON.stringify({ body }),
      });
      return parseReply(response);
    },

    agentText: (workloadId) =>
      read(`/api/workloads/${encodeURIComponent(workloadId)}/account`, parseAgentText),

    gates: (workloadId) =>
      read(
        `/api/workloads/${encodeURIComponent(workloadId)}/gates`,
        parseGates,
      ),

    verdicts: (repository, number) =>
      read(`/api/tickets/${repository}/${number}/verdicts`, parseVerdicts),

    reviewEffort: (repository, number) =>
      read(
        `/api/tickets/${repository}/${number}/review-effort`,
        parseReviewEffort,
      ),

    deviceTokens: () => read("/api/device-tokens", parseDeviceTokens),

    makeDeviceToken: (name) =>
      write("/api/device-tokens", { name }, (body) => {
        const secret = text(fields(body)["token"]);
        if (secret === "") throw shapeError();
        return { token: parseDeviceToken(body), secret };
      }),

    revokeDeviceToken: (id) =>
      write(`/api/device-tokens/${encodeURIComponent(id)}/revoke`, {}, () => null),
  };

  async function write<T>(path: string, payload: unknown, parse: (body: unknown) => T): Promise<Written<T>> {
    const token = await csrfToken();
    if (token === null) return { ok: false, error: "Your session cannot make this change: sign in again." };
    try {
      const response = await fetcher(path, {
        method: "POST",
        credentials: "same-origin",
        headers: { "content-type": "application/json", "x-csrf-token": token },
        body: JSON.stringify(payload),
      });
      const body: unknown = await response.json().catch(() => null);
      if (!response.ok) {
        const error = errorOf(body);
        return { ok: false, error: error ?? "The change was not made." };
      }
      return { ok: true, value: parse(body) };
    } catch {
      return { ok: false, error: "The change could not be sent, and may not have been made." };
    }
  }

  async function csrfToken(): Promise<string | null> {
    const response = await get("/api/csrf");
    if (!response.ok) return null;
    try {
      const token = fields(await response.json())["csrfToken"];
      return typeof token === "string" && token !== "" ? token : null;
    } catch {
      return null;
    }
  }
}

function shapeError(): ApiError {
  return new ApiError(200, "an answer is not in the shape the API promises");
}

type Fields = Readonly<Record<string, unknown>>;

function fields(value: unknown): Fields {
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    return value as Fields;
  }
  throw shapeError();
}

function list(value: unknown): readonly unknown[] {
  if (Array.isArray(value)) return value as readonly unknown[];
  throw shapeError();
}

function text(value: unknown): string {
  if (typeof value === "string") return value;
  throw shapeError();
}

function count(value: unknown): number {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  throw shapeError();
}

/**
 * A web address the page may link to, or null. A string is not enough: a `javascript:` or `data:`
 * address in an `href` runs when it is followed, so only an http or https one is kept.
 */
export function webUrl(value: unknown): string | null {
  if (typeof value !== "string") return null;
  try {
    const { protocol } = new URL(value);
    return protocol === "http:" || protocol === "https:" ? value : null;
  } catch {
    return null;
  }
}

function maybeText(value: unknown): string | null {
  return value === null || value === undefined ? null : text(value);
}

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T {
  const word = text(value);
  const found = allowed.find((known) => known === word);
  if (found === undefined) throw shapeError();
  return found;
}

function maybeOneOf<T extends string>(value: unknown, allowed: readonly T[]): T | null {
  return value === null || value === undefined ? null : oneOf(value, allowed);
}

function maybeFields(value: unknown): Fields | null {
  return value === null || value === undefined ? null : fields(value);
}

/** The `error` an answer carries as text, or null where it carries none or is not an object. */
function errorOf(body: unknown): string | null {
  const error = typeof body === "object" && body !== null ? (body as Fields)["error"] : undefined;
  return typeof error === "string" ? error : null;
}

function totals(value: unknown): Totals {
  const entries = Object.entries(fields(value)).map(([unit, amount]) => [unit, count(amount)] as const);
  return Object.fromEntries(entries);
}

function parseSession(body: unknown): Session {
  return { login: text(fields(body)["login"]) };
}

const pullStates = ["open", "merged", "closed"] as const;
const pullChecks = ["passing", "failing", "pending", "none"] as const;

function parsePullRequest(value: unknown): PullRequest | null {
  if (value === null || value === undefined) return null;
  const pull = fields(value);
  const state = pullStates.find((s) => s === pull["state"]);
  const checks = pullChecks.find((c) => c === pull["checks"]);
  if (state === undefined || checks === undefined) throw new Error("a pull request has a state or checks that is not known");
  return { number: count(pull["number"]), url: webUrl(text(pull["url"])), state, checks };
}

function parseTickets(body: unknown): readonly TicketSummary[] {
  return list(fields(body)["tickets"]).map((raw) => {
    const row = fields(raw);
    const latest = maybeFields(row["latest"]);
    const waiting = maybeFields(row["waiting"]);
    return {
      repository: text(row["repository"]),
      number: count(row["number"]),
      title: maybeText(row["title"]),
      workloads: count(row["workloads"]),
      settledAt: maybeText(row["settled_at"]),
      latest: latest && {
        id: text(latest["id"]),
        state: text(latest["state"]),
        kind: text(latest["kind"]),
        at: text(latest["at"]),
      },
      waiting: waiting && {
        since: maybeText(waiting["since"]),
        approvedBy: maybeText(waiting["approved_by"]),
        noWorker: waiting["no_worker"] === true,
      },
      pullRequest: parsePullRequest(row["pull_request"]),
      runs: list(row["runs"]).map((raw) => {
        const run = fields(raw);
        return {
          kind: text(run["kind"]),
          state: text(run["state"]),
          lens: maybeText(run["lens"]),
          at: text(run["at"]),
          failedGate: maybeText(run["failed_gate"]),
          verdict: maybeOneOf(run["verdict"], verdictWords),
        };
      }),
      spendUsd: typeof row["spend_usd"] === "number" ? row["spend_usd"] : 0,
      needs: parseNeeds(row["needs"]),
      held: maybeText(row["held"]),
      approvedAt: maybeText(row["approved_at"]),
      mergedAt: maybeText(row["merged_at"]),
    };
  });
}

function parseQueue(body: unknown): readonly QueueEntry[] {
  return list(fields(body)["waiting"]).map((raw) => {
    const row = fields(raw);
    return {
      id: text(row["id"]),
      repository: text(row["repository"]),
      ticket: count(row["ticket"]),
      title: maybeText(row["title"]),
      kind: oneOf(row["kind"], workKinds),
      lens: maybeText(row["lens"]),
      createdAt: text(row["created_at"]),
      dueAt: maybeText(row["due_at"]),
      pinned: row["pinned"] === true,
      waitsFor: text(row["waits_for"]),
    };
  });
}

function parseWrong(value: unknown): Finding["wrong"] {
  const wrong = maybeFields(value);
  return wrong && { by: text(wrong["by"]), at: text(wrong["at"]) };
}

function parseFindings(body: unknown): readonly Finding[] {
  return list(fields(body)["findings"]).map((raw) => {
    const row = fields(raw);
    return {
      workload: text(row["workload"]),
      key: text(row["key"]),
      source: oneOf(row["source"], findingSources),
      lens: text(row["lens"]),
      round: count(row["round"]),
      title: text(row["title"]),
      severity: maybeText(row["severity"]),
      location: maybeText(row["location"]),
      evidence: maybeText(row["evidence"]),
      revision: maybeText(row["revision"]),
      outcome: maybeOneOf(row["outcome"], findingOutcomes),
      saidBy: maybeText(row["said_by"]),
      wrong: parseWrong(row["wrong"]),
    };
  });
}

function maybeNumber(value: unknown): number | null {
  return value === null || value === undefined ? null : count(value);
}

function parseRefusal(value: unknown): FleetRefusal | null {
  const row = maybeFields(value);
  return row && { reason: text(row["reason"]), sample: count(row["sample"]), needed: count(row["needed"]) };
}

function parseFleetError(value: unknown): FleetError {
  const row = fields(value);
  return { predicted: maybeNumber(row["predicted"]), actual: maybeNumber(row["actual"]), error: maybeNumber(row["error"]) };
}

function parseFleet(body: unknown): FleetReport {
  const report = fields(body);
  const observed = fields(report["observed"]);
  const prediction = maybeFields(report["prediction"]);
  const model = maybeFields(report["model"]);
  const constraints = maybeFields(report["constraints"]);
  const backtest = fields(report["backtest"]);
  return {
    to: text(report["to"]),
    slots: count(report["slots"]),
    limit: count(report["limit"]),
    windowDays: count(report["window_days"]),
    horizonDays: count(report["horizon_days"]),
    minRuns: count(report["min_runs"]),
    observed: {
      days: count(observed["days"]),
      runs: count(observed["runs"]),
      arrivals: count(observed["arrivals"]),
      deliveredTickets: count(observed["delivered_tickets"]),
    },
    prediction: prediction && {
      slots: count(prediction["slots"]),
      limit: count(prediction["limit"]),
      arrivalsPerDay: count(prediction["arrivals_per_day"]),
      admittedPerDay: count(prediction["admitted_per_day"]),
      capacityPerDay: count(prediction["capacity_per_day"]),
      runsPerDay: count(prediction["runs_per_day"]),
      busySlots: count(prediction["busy_slots"]),
      runSeconds: count(prediction["run_seconds"]),
      utilisation: count(prediction["utilisation"]),
      stable: prediction["stable"] === true,
      backlogGrowthPerDay: count(prediction["backlog_growth_per_day"]),
      meanWaitSeconds: maybeNumber(prediction["mean_wait_seconds"]),
      costPerDay: maybeNumber(prediction["cost_per_day"]),
      ticketsPerDay: maybeNumber(prediction["tickets_per_day"]),
      costPerTicket: maybeNumber(prediction["cost_per_ticket"]),
      extrapolated: prediction["extrapolated"] === true,
    },
    refused: parseRefusal(report["refused"]),
    model: model && {
      runs: count(model["runs"]),
      arrivalsPerDay: count(model["arrivals_per_day"]),
      baseSeconds: count(model["base_seconds"]),
      meanSeconds: count(model["mean_seconds"]),
      slowdown: count(model["slowdown"]),
      slowdownMeasured: fields(model["slowdown_basis"])["measured"] === true,
      slowdownWhy: text(fields(model["slowdown_basis"])["why"]),
      failureShare: count(model["failure_share"]),
      wastedShare: count(model["wasted_share"]),
      usdPerRun: maybeNumber(model["usd_per_run"]),
      runsPerTicket: maybeNumber(model["runs_per_ticket"]),
      cycleDays: maybeNumber(model["cycle_days"]),
      deliveredTickets: count(model["delivered_tickets"]),
      busySlots: count(model["busy_slots"]),
    },
    constraints: constraints && {
      all: list(constraints["all"]).map((raw) => {
        const row = fields(raw);
        return { name: text(row["name"]), ceiling: maybeNumber(row["ceiling"]), figure: text(row["figure"]) };
      }),
      binds: maybeText(constraints["binds"]),
      next: maybeText(constraints["next"]),
      budgetBinds: constraints["budget_binds"] === true,
    },
    backtest: {
      cuts: list(backtest["cuts"]).map((raw) => {
        const cut = fields(raw);
        const errors = maybeFields(cut["errors"]);
        return {
          cut: text(cut["cut"]),
          ends: text(cut["ends"]),
          slots: count(cut["slots"]),
          refused: parseRefusal(cut["refused"]),
          runsPerDay: errors && parseFleetError(errors["runs_per_day"]),
          costPerDay: errors && parseFleetError(errors["cost_per_day"]),
          ticketsPerDay: errors && parseFleetError(errors["tickets_per_day"]),
          meanWaitSeconds: errors && parseFleetError(errors["mean_wait_seconds"]),
        };
      }),
      meanAbsError: maybeNumber(backtest["mean_abs_error"]),
      measured: count(backtest["measured"]),
    },
  };
}

function traceValue(value: unknown): TraceValue {
  if (typeof value === "string" || typeof value === "number" || typeof value === "boolean") return value;
  if (Array.isArray(value)) return value.map((item) => (typeof item === "number" ? item : text(item)));
  return text(value);
}

function parseSpan(raw: unknown): TraceSpan {
  const row = fields(raw);
  return {
    id: text(row["id"]),
    parentId: maybeText(row["parent_id"]),
    name: text(row["name"]),
    kind: text(row["kind"]),
    start: text(row["start"]),
    end: text(row["end"]),
    status: text(row["status"]),
    statusMessage: maybeText(row["status_message"]),
    attributes: Object.fromEntries(Object.entries(fields(row["attributes"])).map(([key, value]) => [key, traceValue(value)])),
    children: list(row["children"]).map(parseSpan),
  };
}

function parseTrace(body: unknown): TicketTrace {
  const trace = fields(body);
  const diagnosis = fields(trace["diagnosis"]);
  return {
    traceId: text(trace["trace_id"]),
    root: parseSpan(trace["root"]),
    notRecorded: list(trace["not_recorded"]).map(text),
    diagnosis: {
      category: text(diagnosis["category"]),
      rule: maybeNumber(diagnosis["rule"]),
      said: text(diagnosis["said"]),
      cites: list(diagnosis["cites"]).map((raw) => {
        const cite = fields(raw);
        return { id: text(cite["id"]), name: text(cite["name"]) };
      }),
    },
  };
}

function parseAttemptDiff(body: unknown): AttemptDiff {
  const diff = fields(body);
  const run = (raw: unknown) => {
    const row = fields(raw);
    return { id: text(row["id"]), kind: text(row["kind"]), state: text(row["state"]) };
  };
  return {
    a: run(diff["a"]),
    b: run(diff["b"]),
    differences: list(diff["differences"]).map((raw) => {
      const row = fields(raw);
      return { field: text(row["field"]), label: text(row["label"]), a: list(row["a"]).map(text), b: list(row["b"]).map(text) };
    }),
    same: list(diff["same"]).map((raw) => {
      const row = fields(raw);
      return { field: text(row["field"]), label: text(row["label"]) };
    }),
  };
}

function parseAlerts(body: unknown): readonly Alert[] {
  return list(fields(body)["alerts"]).map((raw) => {
    const row = fields(raw);
    return { key: text(row["key"]), name: text(row["name"]), detail: text(row["detail"]), runbook: text(row["runbook"]) };
  });
}

const sloStatuses = ["ok", "burnt", "unknown"] as const;

function parseSlo(body: unknown): SloReport {
  const report = fields(body);
  return {
    from: text(report["from"]),
    to: text(report["to"]),
    windowDays: count(report["window_days"]),
    minSample: count(report["min_sample"]),
    indicators: list(report["indicators"]).map((raw) => {
      const row = fields(raw);
      const budget = maybeFields(row["budget"]);
      return {
        key: text(row["key"]),
        name: text(row["name"]),
        measures: text(row["measures"]),
        objective: text(row["objective"]),
        cannotKnow: text(row["cannot_know"]),
        status: oneOf(row["status"], sloStatuses),
        unknown: maybeText(row["unknown"]),
        value: maybeNumber(row["value"]),
        sample: count(row["sample"]),
        sampleUnit: text(row["sample_unit"]),
        budget: budget && {
          allowed: count(budget["allowed"]),
          used: count(budget["used"]),
          remaining: count(budget["remaining"]),
          remainingShare: count(budget["remaining_share"]),
          unit: text(budget["unit"]),
        },
        lookAt: list(row["look_at"]).map(text),
        tickets: list(row["tickets"]).map((t) => {
          const ticket = fields(t);
          return { repository: text(ticket["repository"]), number: count(ticket["number"]), why: text(ticket["why"]) };
        }),
        causes: row["causes"] === undefined ? null : totals(row["causes"]),
      };
    }),
  };
}

function repositoryQuery(repository: string | null): string {
  return repository === null ? "" : `?repository=${encodeURIComponent(repository)}`;
}

function flag(value: unknown): boolean {
  if (typeof value === "boolean") return value;
  throw shapeError();
}

function parseAgreement(raw: unknown): Agreement {
  const row = fields(raw);
  return {
    n: count(row["n"]),
    agreement: maybeNumber(row["agreement"]),
    falsePass: maybeNumber(row["false_pass"]),
    falseFail: maybeNumber(row["false_fail"]),
    enough: flag(row["enough"]),
    belowThreshold: flag(row["below_threshold"]),
  };
}

function parseLabelQueue(body: unknown): LabelQueue {
  const row = fields(body);
  const raw = row["item"];
  let item: LabelItem | null = null;
  if (raw !== null && raw !== undefined) {
    const entry = fields(raw);
    const shown = fields(entry["shown"]);
    item = {
      kind: oneOf(entry["kind"], labelKinds),
      id: text(entry["id"]),
      judge: text(entry["judge"]),
      judgeCall: oneOf(entry["judge_call"], calls),
      repository: text(entry["repository"]),
      ticket: count(entry["ticket"]),
      model: maybeText(entry["model"]),
      version: maybeText(entry["version"]),
      summary: text(shown["summary"]),
      details: list(shown["details"]).map((detail) => ({ label: text(fields(detail)["label"]), text: text(fields(detail)["text"]) })),
    };
  }
  return { item, labelled: count(row["labelled"]), remaining: count(row["remaining"]) };
}

function parseCalibration(body: unknown): Calibration {
  const row = fields(body);
  const thresholds = fields(row["thresholds"]);
  return {
    minAgreement: count(thresholds["min_agreement"]),
    minSample: count(thresholds["min_sample"]),
    judges: list(row["judges"]).map((raw) => {
      const judge = fields(raw);
      const flip = fields(judge["flip"]);
      return {
        ...parseAgreement(judge),
        judge: text(judge["judge"]),
        byVersion: list(judge["by_version"]).map((version) => ({
          ...parseAgreement(version),
          model: maybeText(fields(version)["model"]),
          version: maybeText(fields(version)["version"]),
        })),
        flip: { inputs: count(flip["inputs"]), flipped: count(flip["flipped"]), rate: maybeNumber(flip["rate"]) },
      };
    }),
  };
}

function parseSchedule(body: unknown): Schedule {
  const row = fields(body);
  return {
    open: count(row["open"]),
    limit: count(row["limit"]),
    inFlight: count(row["in_flight"]),
    needsYou: count(row["needs_you"]),
  };
}

function parseNeeds(raw: unknown): Needs | null {
  if (raw === null || raw === undefined) return null;
  const needs = fields(raw);
  if (needs["kind"] === "question") return { kind: "question", text: text(needs["text"]) };
  if (needs["kind"] === "cancelled") return { kind: "cancelled" };
  if (needs["kind"] === "verdict")
    return { kind: "verdict", verdict: oneOf(needs["verdict"], verdictWords), holding: list(needs["holding"]).map(text) };
  if (needs["kind"] === "failure")
    return { kind: "failure", step: text(needs["step"]), runs: count(needs["runs"]), reason: maybeText(needs["reason"]) };
  throw shapeError();
}

function parseRun(body: unknown): RunDetail {
  const run = fields(body);
  return {
    id: text(run["id"]),
    repository: text(run["repository"]),
    ticket: count(run["ticket_number"]),
    kind: text(run["kind"]),
    state: text(run["state"]),
    startedAt: maybeText(run["started_at"]),
    finishedAt: maybeText(run["finished_at"]),
    did: maybeText(run["did"]),
    branch: parseBranch(run["branch"]),
    failedGate: maybeText(run["failed_gate"]),
    contextUse: parseContextUse(run["context_use"]),
    refused: (run["refused"] === undefined ? [] : list(run["refused"])).map((value) => {
      const refusal = fields(value);
      return { layer: text(refusal["layer"]), what: text(refusal["what"]), why: text(refusal["why"]) };
    }),
    actionJudgements: (run["action_judgements"] === undefined ? [] : list(run["action_judgements"])).map((value) => {
      const judged = fields(value);
      return {
        index: count(judged["index"]),
        kind: text(judged["kind"]),
        call: text(judged["call"]),
        verdict: oneOf(judged["verdict"], actionVerdicts),
        evidence: maybeText(judged["evidence"]),
        reason: maybeText(judged["reason"]),
      };
    }),
  };
}

function parseContextUse(value: unknown): ContextUse | null {
  const used = maybeFields(value);
  return (
    used && {
      requests: count(used["requests"]),
      peakInputTokens: count(used["peak_input_tokens"]),
      inputTokens: count(used["input_tokens"]),
      cacheCreationTokens: count(used["cache_creation_tokens"]),
      cacheReadTokens: count(used["cache_read_tokens"]),
      cacheReadShare: maybeNumber(used["cache_read_share"]),
      compactions: count(used["compactions"]),
    }
  );
}

function parseTicket(body: unknown): TicketDetail {
  const ticket = fields(body);
  const spend = fields(ticket["spend"]);
  return {
    repository: text(ticket["repository"]),
    number: count(ticket["number"]),
    title: maybeText(ticket["title"]),
    url: webUrl(maybeText(ticket["url"])),
    pullRequest: parsePullRequest(ticket["pull_request"]),
    approvedAt: maybeText(ticket["approved_at"]),
    mergedAt: maybeText(ticket["merged_at"]),
    needs: parseNeeds(ticket["needs"]),
    workloads: list(ticket["workloads"]).map((raw) => {
      const run = fields(raw);
      return {
        id: text(run["id"]),
        kind: text(run["kind"]),
        state: text(run["state"]),
        approvedBy: maybeText(run["approved_by"]),
        createdAt: text(run["created_at"]),
        startedAt: maybeText(run["started_at"]),
        finishedAt: maybeText(run["finished_at"]),
        ...(run["lens"] === undefined ? {} : { lens: maybeText(run["lens"]) }),
        ...(run["ticket_sha256"] === undefined ? {} : { ticketText: maybeText(run["ticket_sha256"]) }),
        ...(run["verdict"] === undefined ? {} : { verdict: maybeOneOf(run["verdict"], verdictWords) }),
        trigger: parseTrigger(run["trigger"]),
        pushed: parsePushed(run["pushed"]),
        branch: parseBranch(run["branch"]),
        failedGate: maybeText(run["failed_gate"]),
        worker: maybeText(run["worker"]),
        did: maybeText(run["did"]),
        spend: parseRunSpend(run["spend"]),
        provenance: parseProvenance(run["provenance"]),
      };
    }),
    spend: {
      totals: totals(spend["totals"]),
      byKind: Object.fromEntries(
        Object.entries(fields(spend["by_kind"])).map(([kind, value]) => [kind, totals(value)] as const),
      ),
      workloads: count(spend["workloads"]),
    },
  };
}

const triggerKinds = ["gate_failed", "review_blocked", "checks_failed", "base_moved", "unknown"] as const;

function parseTrigger(value: unknown): Trigger | null {
  const trigger = maybeFields(value);
  if (trigger === null) return null;
  switch (oneOf(trigger["kind"], triggerKinds)) {
    case "gate_failed":
      return { kind: "gate_failed", gate: text(trigger["gate"]) };
    case "review_blocked":
      return { kind: "review_blocked", lens: text(trigger["lens"]), findings: count(trigger["findings"]) };
    case "checks_failed":
      return { kind: "checks_failed", checks: list(trigger["checks"]).map(text) };
    case "base_moved":
      return { kind: "base_moved" };
    case "unknown":
      return { kind: "unknown" };
  }
}

function parsePushed(value: unknown): Pushed | null {
  const pushed = maybeFields(value);
  return pushed && { sha: text(pushed["sha"]), url: webUrl(text(pushed["url"])) };
}

function parseBranch(value: unknown): Branch | null {
  const branch = maybeFields(value);
  return branch && { name: text(branch["name"]), url: webUrl(text(branch["url"])) };
}

function parseProvenance(value: unknown): Provenance {
  const provenance = fields(value);
  const plane = fields(provenance["control_plane"]);
  const executor = fields(provenance["executor"]);
  return {
    controlPlane: plane["known"] === true ? { known: true, commit: maybeText(plane["commit"]), commitTime: maybeText(plane["commit_time"]), athenaeumRef: maybeText(plane["athenaeum_ref"]) } : { known: false },
    executor:
      executor["known"] === true
        ? {
            known: true,
            athenaeumTag: maybeText(executor["athenaeum_tag"]),
            athenaeumCommit: maybeText(executor["athenaeum_commit"]),
            commit: maybeText(executor["commit"]),
            commitTime: maybeText(executor["commit_time"]),
            skills: list(executor["skills"]).map(text),
            lenses: list(executor["lenses"]).map(text),
            releaseUrl: webUrl(maybeText(executor["release_url"])),
            skillFiles: list(executor["skill_files"] ?? []).map(parseSkillFile),
          }
        : { known: false },
  };
}

function parseSkillFile(value: unknown): SkillFile {
  const file = fields(value);
  // A use this reader does not know is not guessed at: it reads as not recorded.
  const use = skillUses.find((known) => known === file["use"]);
  const judged = maybeFields(file["judgement"]);
  return {
    name: text(file["name"]),
    sha256: maybeText(file["sha256"]),
    use: use ?? null,
    url: webUrl(maybeText(file["url"])),
    judgement: judged === null ? null : { verdict: oneOf(judged["verdict"], skillVerdicts), evidence: maybeText(judged["evidence"]) },
  };
}

function parseRunSpend(value: unknown): RunSpend {
  const spend = fields(value);
  const kinds = fields(spend["tokens_by_kind"]);
  return {
    usd: count(spend["usd"]),
    tokens: count(spend["tokens"]),
    tokensByKind: {
      input: count(kinds["input"]),
      output: count(kinds["output"]),
      cacheCreation: count(kinds["cache_creation"]),
      cacheRead: count(kinds["cache_read"]),
    },
    running: spend["running"] === true,
  };
}

const NOT_SENT = "The reply could not be sent, and nothing was changed.";

function unsent(error: string): ReplyResult {
  return { commented: false, approved: false, error };
}

// What the API says of a reply, whatever the status: a body that is not its own is "not sent".
async function parseReply(response: Response): Promise<ReplyResult> {
  let body: Fields;
  try {
    body = fields(await response.json());
  } catch {
    return unsent(NOT_SENT);
  }
  const error = errorOf(body);
  const commented = body["commented"] === true;
  const approved = body["approved"] === true;
  if (response.ok) return commented && approved ? { commented, approved, error: null } : unsent(NOT_SENT);
  return { commented, approved, error: error ?? NOT_SENT };
}

function parseQuestions(body: unknown): readonly Question[] {
  return list(fields(body)["questions"]).map((raw) => {
    const row = fields(raw);
    return {
      workload: text(row["workload"]),
      repository: text(row["repository"]),
      ticket: count(row["ticket"]),
      title: maybeText(row["title"]),
      question: text(row["question"]),
      askedAt: maybeText(row["asked_at"]),
      earlierAnswer: maybeText(row["earlier_answer"]),
      about: maybeText(row["about"]),
      recommended: maybeText(row["recommended"]),
    };
  });
}

function parseAgentText(body: unknown): AgentText {
  const text_ = fields(body);
  return {
    account: maybeText(text_["account"]),
    question: maybeText(text_["question"]),
    diagnosis: maybeText(text_["diagnosis"]),
    findings: list(text_["findings"] ?? []).map((raw) => {
      const row = fields(raw);
      return {
        finding: text(row["finding"]),
        changed: text(row["changed"]),
        evidence: text(row["evidence"]),
        cannot: text(row["cannot"]),
      };
    }),
  };
}

function parseGates(body: unknown): readonly Gate[] {
  return list(fields(body)["gates"]).map((raw) => {
    const gate = fields(raw);
    return {
      name: text(gate["name"]),
      outcome: maybeText(gate["outcome"]),
      reason: maybeText(gate["reason"]),
      ciCheck: maybeText(gate["ci_check"]),
      durationMs: maybeNumber(gate["duration_ms"]),
      exitCode: maybeNumber(gate["exit_code"]),
      output: maybeText(gate["output"]),
      omittedLines: maybeNumber(gate["omitted_lines"]) ?? 0,
    };
  });
}

const verdictTriggerKinds = ["merged", "scheduled", "reapproved", "rolled_up", "unknown"] as const;

function parseVerdictTrigger(value: unknown): VerdictTrigger {
  const trigger = fields(value);
  const kind = oneOf(trigger["kind"], verdictTriggerKinds);
  return kind === "merged" ? { kind, pullRequest: maybeText(trigger["pullRequest"]) } : { kind };
}

// A verdict's requirements are the agent's, and a verdict that lacks a field is still shown.
function parseVerdicts(body: unknown): readonly Verdict[] {
  return list(fields(body)["verdicts"]).map((raw) => {
    const row = fields(raw);
    const verdict = fields(row["verdict"]);
    const requirements = Array.isArray(verdict["requirements"])
      ? (verdict["requirements"] as unknown[])
      : [];
    return {
      workload: text(row["workload"]),
      at: maybeText(row["at"]),
      verdict: text(verdict["verdict"]),
      trigger: parseVerdictTrigger(row["trigger"]),
      changes:
        row["changes"] === null || row["changes"] === undefined
          ? null
          : list(row["changes"]).map((raw) => {
              const change = fields(raw);
              return { text: text(change["text"]), change: oneOf(change["change"], requirementChanges) };
            }),
      owed: parseOwed(verdict["owed"]),
      requirements: requirements.map((item) => {
        const requirement = fields(item);
        const evidence =
          typeof requirement["evidence"] === "object" &&
          requirement["evidence"] !== null
            ? (requirement["evidence"] as Fields)
            : {};
        // The contract says where the evidence is as `where`; a verdict kept with `detail` is read as well.
        const place = typeof evidence["where"] === "string" ? evidence["where"] : evidence["detail"];
        return {
          status: text(requirement["status"]),
          text:
            typeof requirement["text"] === "string"
              ? requirement["text"]
              : null,
          evidenceKind:
            typeof evidence["kind"] === "string" ? evidence["kind"] : null,
          evidence: typeof place === "string" ? place : null,
          gap: typeof requirement["gap"] === "string" && requirement["gap"] !== "" ? requirement["gap"] : null,
          settledBy: typeof requirement["settled_by"] === "string" && requirement["settled_by"] !== "" ? requirement["settled_by"] : null,
        };
      }),
    };
  });
}

/** What a verdict says is owed. An item with no words for what is owed is left out, and one lacking another field has it as null. */
function parseOwed(value: unknown): readonly OwedItem[] {
  if (!Array.isArray(value)) return [];
  return (value as unknown[]).flatMap((raw): OwedItem[] => {
    if (typeof raw !== "object" || raw === null) return [];
    const item = raw as Fields;
    const word = (v: unknown): string | null => (typeof v === "string" && v !== "" ? v : null);
    const what = word(item["what"]);
    if (what === null) return [];
    const action = typeof item["action"] === "object" && item["action"] !== null ? (item["action"] as Fields) : {};
    return [
      {
        what,
        run: word(item["run"]),
        when: word(item["when"]),
        settledBy: word(item["settled_by"]),
        arrival: word(item["arrival"]),
        actionDo: word(action["do"]),
        actionWho: word(action["who"]),
      },
    ];
  });
}

function parsePlace(value: unknown): Place | null {
  const place = maybeFields(value);
  return place && { path: text(place["path"]), line: maybeNumber(place["line"]) };
}

function parseReviewEffort(body: unknown): ReviewEffort {
  const effort = fields(body);
  return {
    localRounds: count(effort["local_rounds"]),
    reviews: count(effort["reviews"]),
    revisions: count(effort["revisions"]),
    lenses: list(effort["lenses"]).map((raw) => {
      const lens = fields(raw);
      return {
        lens: text(lens["lens"]),
        reviews: count(lens["reviews"]),
        found: count(lens["found"]),
        resolved: count(lens["resolved"]),
        remaining: count(lens["remaining"]),
        findings: list(lens["findings"]).map((item) => {
          const finding = fields(item);
          const state = text(finding["state"]);
          if (state !== "resolved" && state !== "remaining") throw shapeError();
          return {
            title: text(finding["title"]),
            severity: maybeText(finding["severity"]),
            blocking: finding["blocking"] === true,
            state,
            location: parsePlace(finding["location"]),
            evidence: maybeText(finding["evidence"]),
            revision: maybeText(finding["revision"]),
            raisedRound: count(finding["raised_round"]),
            rounds: list(finding["rounds"]).map(count),
            fixedRound: maybeNumber(finding["fixed_round"]),
            commentUrl: webUrl(maybeText(finding["comment_url"])),
          };
        }),
      };
    }),
  };
}

function parseDays(body: unknown): readonly SpendDay[] {
  return list(fields(body)["days"]).map((raw) => {
    const day = fields(raw);
    return { day: text(day["day"]), totals: totals(day["totals"]) };
  });
}

function totalsByName(value: unknown): Readonly<Record<string, Totals>> {
  return Object.fromEntries(Object.entries(fields(value)).map(([name, spent]) => [name, totals(spent)] as const));
}

function parseOverview(body: unknown): SpendOverview {
  const overview = fields(body);
  return {
    days: list(overview["days"]).map((raw) => {
      const day = fields(raw);
      return {
        day: text(day["day"]),
        totals: totals(day["totals"]),
        byRepository: totalsByName(day["by_repository"]),
        byKind: totalsByName(day["by_kind"]),
        runsFinished: count(day["runs_finished"]),
      };
    }),
    repositories: totalsByName(overview["repositories"]),
    byKind: totalsByName(overview["by_kind"]),
    totals: totals(overview["totals"]),
  };
}

function parseMergedTickets(body: unknown): MergedTickets {
  const merged = fields(body);
  const usd = maybeFields(merged["usd"]);
  return {
    days: count(merged["days"]),
    merged: count(merged["merged"]),
    known: count(merged["known"]),
    usd: usd && { total: count(usd["total"]), mean: count(usd["mean"]), median: count(usd["median"]) },
  };
}

function parseStat(value: unknown): Stat {
  const stat = fields(value);
  return {
    known: count(stat["known"]),
    unknown: count(stat["unknown"]),
    mean: maybeNumber(stat["mean"]),
    median: maybeNumber(stat["median"]),
  };
}

function bandCounts<T extends string>(value: unknown, bands: readonly T[]): Readonly<Record<T, number>> {
  const found = fields(value);
  return Object.fromEntries(bands.map((band) => [band, count(found[band])])) as Record<T, number>;
}

function parseOutcomeRow(value: unknown): OutcomeRow {
  const row = fields(value);
  const delivery = fields(row["delivery"]);
  const merged = fields(row["post_merge"]);
  return {
    name: text(row["name"]),
    tickets: count(row["tickets"]),
    delivery: {
      delivered: count(delivery["delivered"]),
      notDelivered: count(delivery["not_delivered"]),
      open: count(delivery["open"]),
      rate: maybeNumber(delivery["rate"]),
    },
    reviewRounds: parseStat(row["review_rounds"]),
    rework: parseStat(row["rework"]),
    costUsd: parseStat(row["cost_usd"]),
    hoursToMerge: parseStat(row["hours_to_merge"]),
    postMerge: {
      met: count(merged["met"]),
      notMet: count(merged["not_met"]),
      owed: count(merged["owed"]),
      other: count(merged["other"]),
      unjudged: count(merged["unjudged"]),
      rate: maybeNumber(merged["rate"]),
    },
    changeSizes: bandCounts(row["change_sizes"], CHANGE_SIZES),
    ticketSizes: bandCounts(row["ticket_sizes"], TICKET_SIZES),
    laterFixes: null,
  };
}

function words(value: unknown): Readonly<Record<string, string>> {
  return Object.fromEntries(Object.entries(fields(value)).map(([band, said]) => [band, text(said)] as const));
}

function parseOutcomes(body: unknown): OutcomeReport {
  const report = fields(body);
  const filters = fields(report["filters"]);
  const bands = fields(report["bands"]);
  return {
    group: oneOf(report["group"], OUTCOME_GROUPS),
    days: count(report["days"]),
    tickets: count(report["tickets"]),
    changeSize: maybeOneOf(filters["change_size"], CHANGE_SIZES),
    ticketSize: maybeOneOf(filters["ticket_size"], TICKET_SIZES),
    bands: { change: words(bands["change"]), ticket: words(bands["ticket"]) },
    all: parseOutcomeRow(report["all"]),
    groups: list(report["groups"]).map(parseOutcomeRow),
    laterFixes: text(fields(report["later_fixes"])["status"]),
  };
}

function parseDeviceToken(body: unknown): DeviceToken {
  // Only these fields are read: a token's secret is not a field of what a list can show.
  const row = fields(body);
  return {
    id: text(row["id"]),
    name: text(row["name"]),
    createdAt: text(row["createdAt"]),
    lastSeenAt: maybeText(row["lastSeenAt"]),
    revokedAt: maybeText(row["revokedAt"]),
    connected: row["connected"] === true,
    running: count(row["running"]),
    slots: Math.max(1, count(row["slots"])),
  };
}

function parseDeviceTokens(body: unknown): readonly DeviceToken[] {
  return list(fields(body)["tokens"]).map(parseDeviceToken);
}
