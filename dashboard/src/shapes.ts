// Every object the control plane sends the dashboard, described once. The type a page uses is the
// description's own (`Type`), the parser is its `read`, and the answers the browser tests write under the
// wire's names are its `write`: see `schema.ts`. A field is added here and nowhere else.
import {
  bool,
  count,
  field,
  fields,
  isTrue,
  link,
  list,
  many,
  manyNum,
  manyText,
  maybeFields,
  maybeNested,
  maybeNum,
  maybeNumber,
  maybeStr,
  maybeWord,
  nested,
  num,
  object,
  optional,
  requiredLink,
  spent,
  spentBy,
  str,
  text,
  totals,
  variants,
  whenKnown,
  word,
  type Schema,
  type Totals,
  type Type,
} from "./schema";

/** What a workload is for, as the control plane names its kinds. */
export const workKinds = ["implementation", "revision", "review", "completeness", "gap"] as const;
export type WorkKind = (typeof workKinds)[number];

/** What a judging of a ticket said, as the control plane keeps it. */
export const verdictWords = ["met", "owed", "not_met", "cannot_judge"] as const;
export type JudgingVerdict = (typeof verdictWords)[number];

export const findingSources = ["before the push", "review"] as const;
/** Where a finding was made: before the push, or in a review of the pushed change. */
export type FindingSource = (typeof findingSources)[number];

export const findingOutcomes = ["fixed", "rejected"] as const;
/** What a later reading said of a finding. */
export type FindingOutcome = (typeof findingOutcomes)[number];

export const actionVerdicts = ["serves", "side_effect", "unknown"] as const;
/** What the action judge said of one call: it serves the ticket, it is a side effect, or it could not tell. */
export type ActionVerdict = (typeof actionVerdicts)[number];

export const labelKinds = ["finding", "requirement_verdict", "skill_followed", "action_judged", "lens_approval"] as const;
/** What a person may label: a finding a lens raised, a requirement a verdict judged, whether a skill was followed, whether a call served the ticket, or whether a lens was right to approve a change. */
export type LabelKind = (typeof labelKinds)[number];

export const calls = ["pass", "fail"] as const;
/** A call on something a judge said: it passes, or it fails. */
export type Call = (typeof calls)[number];

export const skillUses = ["loaded", "offered", "given"] as const;
/** How the agent came to have a skill: it loaded it, was offered it, or was given it. */
export type SkillUse = (typeof skillUses)[number];

export const skillVerdicts = ["followed", "not_followed", "unknown"] as const;
/** Whether a skill was followed, as the judge said. */
export type SkillVerdict = (typeof skillVerdicts)[number];

export const requirementChanges = ["newly_met", "newly_unmet", "unchanged_met", "unchanged_unmet", "new", "removed"] as const;
/** What changed in one requirement since the verdict before. */
export type RequirementChange = (typeof requirementChanges)[number];

export const OUTCOME_GROUPS = ["skill", "lens", "release", "model"] as const;
export type OutcomeGroup = (typeof OUTCOME_GROUPS)[number];
export const CHANGE_SIZES = ["small", "medium", "large", "unknown"] as const;
export type ChangeSize = (typeof CHANGE_SIZES)[number];
export const TICKET_SIZES = ["small", "medium", "large", "epic", "unknown"] as const;
export type TicketSize = (typeof TICKET_SIZES)[number];

const sloStatuses = ["ok", "burnt", "unknown"] as const;
export type SloStatus = (typeof sloStatuses)[number];

const pullStates = ["open", "merged", "closed"] as const;
const pullChecks = ["passing", "failing", "pending", "none"] as const;

export type { Totals };

export const session = object({ login: str("login") });
export type Session = Type<typeof session>;

// --- a ticket, and the board it is on ---

/** A ticket's pull request as the control plane last recorded it, never read from the code host. */
export const pullRequest = object({
  number: num("number"),
  /** Where the code host shows it, or null where the address sent is not a web address. */
  url: requiredLink("url"),
  state: word("state", pullStates),
  checks: word("checks", pullChecks),
});
export type PullRequest = Type<typeof pullRequest>;

/** A ticket waiting for work to start. `since` is null where the control plane does not hold the time. */
export const waiting = object({
  since: maybeStr("since"),
  approvedBy: maybeStr("approved_by"),
  /** True for a queued workload that no worker has claimed, as no executor of its approver is connected. */
  noWorker: isTrue("no_worker"),
});
export type Waiting = Type<typeof waiting>;

/** One workload of a ticket, as far as the track needs to know it. */
export const trackRun = object({
  kind: str("kind"),
  state: str("state"),
  /** The lens of a review, or null for any other workload. */
  lens: maybeStr("lens"),
  at: str("at"),
  /** The gate a failed run stopped at, or null when it stopped at none. */
  failedGate: maybeStr("failed_gate"),
  /** What a judging said, or null for a run that is not one or has not said. */
  verdict: maybeWord("verdict", verdictWords),
});
export type TrackRun = Type<typeof trackRun>;

export const handOverAnswers = ["confirm", "wrong"] as const;
export type HandOverAnswerWord = (typeof handOverAnswers)[number];

/** A person's answer to what a pull request was handed over for: which, why, who gave it and when. */
export const handOverAnswer = object({
  answer: word("answer", handOverAnswers),
  reason: maybeStr("reason"),
  by: maybeStr("by"),
  at: maybeStr("at"),
});
export type HandOverAnswer = Type<typeof handOverAnswer>;

/** What a ticket needs from a person: its question, what settle handed over, or the step its runs failed at. */
export const needs = variants("kind", {
  question: object({ text: str("text") }),
  hand_over: object({ text: str("text"), checks: manyText("checks"), answer: maybeNested("answer", handOverAnswer) }),
  failure: object({ step: str("step"), runs: num("runs"), reason: maybeStr("reason") }),
  verdict: object({ verdict: word("verdict", verdictWords), holding: manyText("holding") }),
  cancelled: object({}),
});
export type Needs = Type<typeof needs>;

export const stalledKinds = ["no_worker", "disk", "held", "worker", "check", "pull_request"] as const;
/** What a stalled ticket waits for: no worker connected for its approver, every worker refusing for disk, a hold, a worker to claim it, a check, or its pull request. */
export type StalledKind = (typeof stalledKinds)[number];

/** A ticket that is waiting with nothing happening: since when, what it waits for, and in words why. */
export const stalled = object({
  /** When something last happened to the ticket. */
  since: str("since"),
  waitingFor: word("waiting_for", stalledKinds),
  text: str("text"),
});
export type Stalled = Type<typeof stalled>;

export const ticketSummary = object({
  repository: str("repository"),
  number: num("number"),
  title: maybeStr("title"),
  workloads: num("workloads"),
  settledAt: maybeStr("settled_at"),
  /** The latest run, or null for an approved ticket that has no run yet. */
  latest: maybeNested("latest", object({ id: str("id"), state: str("state"), kind: str("kind"), at: str("at") })),
  /** Present while the ticket waits for a run to start: no workload yet, or a queued one. */
  waiting: maybeNested("waiting", waiting),
  /** The ticket's pull request, or null when it has none. */
  pullRequest: maybeNested("pull_request", pullRequest),
  /** The ticket's workloads, oldest first: what its track is drawn from. */
  runs: many("runs", trackRun),
  /** What the ticket's runs have cost, in dollars. */
  spendUsd: field("spend_usd", (value) => (typeof value === "number" ? value : 0)),
  /** What the ticket asks of a person, or null when it asks nothing. */
  needs: maybeNested("needs", needs),
  /** Why its waiting work is not being done, when something holds it. */
  held: maybeStr("held"),
  /** Set when the ticket is waiting and nothing has happened for the stalled time. */
  stalled: maybeNested("stalled", stalled),
  /** When a person last approved the ticket, or null where the control plane does not hold it. */
  approvedAt: maybeStr("approved_at"),
  /** When its pull request merged, or null while it has not. */
  mergedAt: maybeStr("merged_at"),
});
export type TicketSummary = Type<typeof ticketSummary>;

/** A run not yet given, as the queue lists it. */
export const queueEntry = object({
  id: str("id"),
  repository: str("repository"),
  ticket: num("ticket"),
  title: maybeStr("title"),
  kind: word("kind", workKinds),
  lens: maybeStr("lens"),
  createdAt: str("created_at"),
  dueAt: maybeStr("due_at"),
  pinned: isTrue("pinned"),
  waitsFor: str("waits_for"),
});
export type QueueEntry = Type<typeof queueEntry>;

/** The tickets that count against the limit on open ones, and the limit now. */
export const schedule = object({ open: num("open"), limit: num("limit"), inFlight: num("in_flight"), needsYou: num("needs_you") });
export type Schedule = Type<typeof schedule>;

// --- a run ---

/** Why a revision was started: what it was told when it was made. `unknown` is a revision kept before that was recorded. */
export const trigger = variants("kind", {
  gate_failed: object({ gate: str("gate") }),
  review_blocked: object({ lens: str("lens"), findings: num("findings") }),
  checks_failed: object({ checks: manyText("checks") }),
  base_moved: object({}),
  unknown: object({}),
});
export type Trigger = Type<typeof trigger>;

/** What one run spent. Dollars are not split by kind of token, because the ledger holds no such figure. */
export const runSpend = object({
  usd: num("usd"),
  tokens: num("tokens"),
  tokensByKind: nested(
    "tokens_by_kind",
    object({ input: num("input"), output: num("output"), cacheCreation: num("cache_creation"), cacheRead: num("cache_read") }),
  ),
  /** True while the run goes on, in which case the figures are what it has spent so far. */
  running: isTrue("running"),
});
export type RunSpend = Type<typeof runSpend>;

/** The judge's word on one skill of a run, with the quotation of the run it rests on. */
export const skillJudgement = object({ verdict: word("verdict", skillVerdicts), evidence: maybeStr("evidence") });
export type SkillJudgement = Type<typeof skillJudgement>;

/** A skill of a run: its name, the hash of its text, how it was used, and the page of its text at the release the run was built with. */
export const skillFile = object({
  name: str("name"),
  sha256: maybeStr("sha256"),
  // A use this reader does not know is not guessed at: it reads as not recorded.
  use: field("use", (value) => skillUses.find((known) => known === value) ?? null),
  url: link("url"),
  /** What a model judged of whether the run followed the skill, a reading to be checked; null where the run was not judged. */
  judgement: maybeNested("judgement", skillJudgement),
});
export type SkillFile = Type<typeof skillFile>;

/** What ran a run's agent: the control plane that made the run and the executor that ran it. A part the run was kept without is not known, and is never filled in from what is set today. */
export const provenance = object({
  controlPlane: nested(
    "control_plane",
    whenKnown({
      commit: maybeStr("commit"),
      /** When the commit it was built from was made, or null where that is not recorded. */
      commitTime: maybeStr("commit_time"),
      athenaeumRef: maybeStr("athenaeum_ref"),
    }),
  ),
  executor: nested(
    "executor",
    whenKnown({
      /** The Athenaeum release the executor was built with, as its tag. */
      athenaeumTag: maybeStr("athenaeum_tag"),
      athenaeumCommit: maybeStr("athenaeum_commit"),
      /** The commit the executor was built from. */
      commit: maybeStr("commit"),
      /** When the commit it was built from was made, or null where that is not recorded. */
      commitTime: maybeStr("commit_time"),
      /** The name of each skill the run loaded. Empty both for a run that used none and for one kept before skills were recorded. */
      skills: manyText("skills"),
      lenses: manyText("lenses"),
      /** The page of the Athenaeum release the executor was built with, or null when the release is not known. */
      releaseUrl: link("release_url"),
      /** Each skill the run was given, with its hash, how the agent came to have it and where its text is. */
      skillFiles: field<readonly SkillFile[]>(
        "skill_files",
        (value) => list(value ?? []).map(skillFile.read),
        (files) => files.map(skillFile.write),
      ),
    }),
  ),
});
export type Provenance = Type<typeof provenance>;

/** The branch a run pushed, and where the code host shows it. */
export const branch = object({ name: str("name"), url: requiredLink("url") });
export type Branch = Type<typeof branch>;

/** The commit a run put on its branch, and where the code host shows it. */
export const pushed = object({ sha: str("sha"), url: requiredLink("url") });
export type Pushed = Type<typeof pushed>;

export const run = object({
  id: str("id"),
  kind: str("kind"),
  state: str("state"),
  approvedBy: maybeStr("approved_by"),
  createdAt: str("created_at"),
  startedAt: maybeStr("started_at"),
  finishedAt: maybeStr("finished_at"),
  /** The lens of a review run, when the control plane says it. */
  lens: optional(maybeStr("lens")),
  /** The hash of the ticket text the run was given, when its record keeps one. */
  ticketText: optional(maybeStr("ticket_sha256")),
  /** What a judging said, when the control plane says it. */
  verdict: optional(maybeWord("verdict", verdictWords)),
  /** Why a revision started, or null for a run that is not a revision. */
  trigger: maybeNested("trigger", trigger),
  /** The commit the run pushed, or null for a run that pushed none. */
  pushed: maybeNested("pushed", pushed),
  /** The branch the run pushed, and where the code host shows it, or null for a run that pushed none. */
  branch: maybeNested("branch", branch),
  /** The gate the run stopped at, or null when it stopped at none. */
  failedGate: maybeStr("failed_gate"),
  /** The name of the device that ran it, or null when no worker is recorded for it. */
  worker: maybeStr("worker"),
  /** What the run did, in one sentence the control plane says from its record, or null for a run that has not finished. Never what the agent wrote. */
  did: maybeStr("did"),
  spend: nested("spend", runSpend),
  /** What ran it. */
  provenance: nested("provenance", provenance),
});
export type Run = Type<typeof run>;

/** What a run's model requests read as context, as its record says. */
export const contextUse = object({
  requests: num("requests"),
  /** The largest single request's input, cache tokens included. */
  peakInputTokens: num("peak_input_tokens"),
  inputTokens: num("input_tokens"),
  cacheCreationTokens: num("cache_creation_tokens"),
  cacheReadTokens: num("cache_read_tokens"),
  /** Cache-read tokens as a share of all input, from 0 to 1, or null where no input was reported. */
  cacheReadShare: maybeNum("cache_read_share"),
  /** How many times the runtime said it compacted the conversation. Zero is none reported. */
  compactions: num("compactions"),
});
export type ContextUse = Type<typeof contextUse>;

/** One action the guardrails refused, and the layer that refused it. */
export const refusal = object({ layer: str("layer"), what: str("what"), why: str("why") });
export type Refusal = Type<typeof refusal>;

/** One search or page a run's agent looked up outside its workspace. */
export const reachedItem = object({ kind: maybeStr("kind"), target: str("target") });
export type ReachedItem = Type<typeof reachedItem>;

/** One call of a run, as the action judge read it before the push. A model's reading, never a fact. */
export const actionJudgement = object({
  index: num("index"),
  /** `shell`, `write`, `fetch`, `search`, `subagent` or `other`. */
  kind: str("kind"),
  /** The call, cut to 300 characters, with secrets taken out. */
  call: str("call"),
  verdict: word("verdict", actionVerdicts),
  /** A quotation of the call that supports the verdict, or null where the verdict is unknown. */
  evidence: maybeStr("evidence"),
  reason: maybeStr("reason"),
});
export type ActionJudgement = Type<typeof actionJudgement>;

/** A list that is there to be read, or is empty where the control plane does not say it. */
const manyOrNone = <T>(wire: string, schema: Schema<T>) =>
  field<readonly T[]>(
    wire,
    (value) => (value === undefined ? [] : list(value)).map(schema.read),
    (items) => items.map(schema.write),
  );

/** A list that is null where the control plane says it was not recorded, and read where it sent one, empty or not. */
const maybeMany = <T>(wire: string, schema: Schema<T>) =>
  field<readonly T[] | null>(
    wire,
    (value) => (value === undefined || value === null ? null : list(value).map(schema.read)),
    (items) => (items === null ? null : items.map(schema.write)),
  );

/** The agent session a run was: the runtime it asked for, the session id that runtime reported and the container its commands ran in. What was not recorded is null, never made up. */
export const agentSession = object({
  runtime: maybeStr("runtime"),
  sessionId: maybeStr("session_id"),
  container: maybeStr("container"),
});
export type AgentSession = Type<typeof agentSession>;

/** One sitting of a person in a run's container after it ended: who, when and for how long. It has no field for what was said, and the turns in it are a person's. */
export const interactiveSession = object({
  osUser: maybeStr("os_user"),
  githubLogin: maybeStr("github_login"),
  startedAt: str("started_at"),
  endedAt: str("ended_at"),
  seconds: num("seconds"),
  exitCode: maybeNum("exit_code"),
  turnsBy: str("turns_by"),
  process: num("process"),
});
export type InteractiveSession = Type<typeof interactiveSession>;

/** One run, as the run's page shows it. Its `reason` is not here: see the note at the top of `api.ts`. */
export const runDetail = object({
  id: str("id"),
  repository: str("repository"),
  ticket: num("ticket_number"),
  kind: str("kind"),
  state: str("state"),
  startedAt: maybeStr("started_at"),
  finishedAt: maybeStr("finished_at"),
  /** What the run did, in one sentence, or null for a run that has not finished. */
  did: maybeStr("did"),
  /** The branch the run pushed, and where the code host shows it, or null for a run that pushed none. */
  branch: maybeNested("branch", branch),
  /** The gate the run stopped at, or null when it stopped at none. */
  failedGate: maybeStr("failed_gate"),
  /** The agent session this run was. An answer that says nothing of it reads as nothing recorded. */
  agent: field<AgentSession>(
    "agent",
    (value) => (value === undefined || value === null ? { runtime: null, sessionId: null, container: null } : agentSession.read(value)),
    agentSession.write,
  ),
  /** What a person did in the run's container after it ended, oldest first: empty for a run nobody sat in. */
  interactiveSessions: manyOrNone("interactive_sessions", interactiveSession),
  /** How large the agent's context grew and how it was served, or null where the run's record has none: unknown, never a run that used none. */
  contextUse: maybeNested("context_use", contextUse),
  /** What was asked of the run and refused it, in order. Empty for a run that had nothing refused. */
  refused: manyOrNone("refused", refusal),
  /** What the action judge said of each call that could change or reach something, in order. Empty for a run that was not asked. */
  actionJudgements: manyOrNone("action_judgements", actionJudgement),
  /** How many subagents the run started, or null where the run was made before that was recorded: unknown, never none. */
  subagentsStarted: maybeNum("subagents_started"),
  /** The searches and pages the run looked up, in order (empty for a run that looked up none), or null where that was not recorded. */
  reached: maybeMany("reached", reachedItem),
});
export type RunDetail = Type<typeof runDetail>;

/** A ticket an agent proposed from this one, as the runtime filed it: with no label, so nothing runs it until a person approves it. */
export const followUp = object({
  title: str("title"),
  number: num("number"),
  url: link("url"),
  /** The labels the agent asked for, which were not applied. */
  askedFor: manyText("asked_for"),
});
export type FollowUp = Type<typeof followUp>;

export const ticketDetail = object({
  repository: str("repository"),
  number: num("number"),
  title: maybeStr("title"),
  url: link("url"),
  /** The ticket's pull request, or null when it has none. */
  pullRequest: maybeNested("pull_request", pullRequest),
  /** When a person last approved the ticket, or null where the control plane does not hold it. */
  approvedAt: maybeStr("approved_at"),
  /** When its pull request merged, or null while it has not. */
  mergedAt: maybeStr("merged_at"),
  /** What the ticket asks of a person, as its row on the board says it, or null when it asks nothing. */
  needs: maybeNested("needs", needs),
  /** The paths the ticket may change, as it named them when its latest run of a change was made: empty when it names none and is not limited. */
  paths: field<readonly string[]>("paths", (value) => (value === undefined ? [] : list(value).map(text))),
  /** What the ticket's waiting work waits for, as the board says it, or null when nothing holds it. When a running ticket holds a path, it names that ticket and the two patterns. */
  held: maybeStr("held"),
  /** Set when the ticket is waiting and nothing has happened for the stalled time. */
  stalled: maybeNested("stalled", stalled),
  /** The tickets the runtime filed from what the ticket's runs proposed, oldest first: empty when none. */
  followUps: manyOrNone("follow_ups", followUp),
  workloads: many("workloads", run),
  spend: nested("spend", object({ totals: spent("totals"), byKind: spentBy("by_kind"), workloads: num("workloads") })),
});
export type TicketDetail = Type<typeof ticketDetail>;

/** One gate a run ran: what it was and what it came to, with the last lines it printed. */
export const gate = object({
  name: str("name"),
  outcome: maybeStr("outcome"),
  reason: maybeStr("reason"),
  ciCheck: maybeStr("ci_check"),
  durationMs: maybeNum("duration_ms"),
  exitCode: maybeNum("exit_code"),
  /** The last lines the gate printed, which can hold private paths: it is read only behind the login. */
  output: maybeStr("output"),
  /** How many lines came before `output` and were left out. */
  omittedLines: field("omitted_lines", (value) => maybeNumber(value) ?? 0),
});
export type Gate = Type<typeof gate>;

// --- findings, questions and what an agent said ---

/** One finding a lens made, and what is known of it. The text is the lens's own words. */
export const finding = object({
  workload: str("workload"),
  /** Names it among the workload's findings, for a mark. */
  key: str("key"),
  source: word("source", findingSources),
  lens: str("lens"),
  round: num("round"),
  title: str("title"),
  severity: maybeStr("severity"),
  location: maybeStr("location"),
  evidence: maybeStr("evidence"),
  revision: maybeStr("revision"),
  /** What a later reading said of it; null where none has. */
  outcome: maybeWord("outcome", findingOutcomes),
  saidBy: maybeStr("said_by"),
  /** A person's word that it was wrong. */
  wrong: maybeNested("wrong", object({ by: str("by"), at: str("at") })),
});
export type Finding = Type<typeof finding>;

/** A run's question, waiting for a person to answer it. */
export const question = object({
  workload: str("workload"),
  repository: str("repository"),
  ticket: num("ticket"),
  title: maybeStr("title"),
  question: str("question"),
  askedAt: maybeStr("asked_at"),
  /** What a person already answered to this same question on this ticket, or null. */
  earlierAnswer: maybeStr("earlier_answer"),
  /** The requirement of the ticket the question is about, as the agent wrote it, or null when it named none. */
  about: maybeStr("about"),
  /** The answer the agent recommends, or null when it gave none. */
  recommended: maybeStr("recommended"),
});
export type Question = Type<typeof question>;

/** What a revision says of one finding it was started by: what it changed and what shows it, or why it cannot. */
export const findingAccount = object({ finding: str("finding"), changed: str("changed"), evidence: str("evidence"), cannot: str("cannot") });
export type FindingAccount = Type<typeof findingAccount>;

/** What an agent wrote in one run: its last message, the question it stopped to ask, what stopped it and what it says of each finding. */
export const agentText = object({
  account: maybeStr("account"),
  question: maybeStr("question"),
  diagnosis: maybeStr("diagnosis"),
  findings: field<readonly FindingAccount[]>(
    "findings",
    (value) => list(value ?? []).map(findingAccount.read),
    (accounts) => accounts.map(findingAccount.write),
  ),
});
export type AgentText = Type<typeof agentText>;

/** What a worker said last of its disk: whether it refuses claims under its floor, the figures, and when it began and stopped refusing. */
export const diskReport = object({
  refusing: bool("refusing"),
  freeBytes: maybeNum("freeBytes"),
  floorBytes: maybeNum("floorBytes"),
  reportedAt: maybeStr("reportedAt"),
  refusingSince: maybeStr("refusingSince"),
  clearedAt: maybeStr("clearedAt"),
});
export type DiskReport = Type<typeof diskReport>;

/** What a worker said its last clean-up of finished runs' workspaces did: how many it removed, the bytes that freed, and when it said so. */
export const cleanupReport = object({
  removed: num("removed"),
  freedBytes: num("freedBytes"),
  at: str("at"),
});
export type CleanupReport = Type<typeof cleanupReport>;

/** One of a person's device tokens. The token itself is never here: it is shown once, on making. */
export const deviceToken = object({
  id: str("id"),
  name: str("name"),
  createdAt: str("createdAt"),
  lastSeenAt: maybeStr("lastSeenAt"),
  revokedAt: maybeStr("revokedAt"),
  /** Whether a worker with this token is connected now. */
  connected: isTrue("connected"),
  /** How many workloads this worker holds a lease on now. */
  running: num("running"),
  /** How many workloads this worker has said it may run at once. */
  slots: field("slots", (value) => Math.max(1, count(value))),
  /** What the worker said last of its disk, or null when it has said nothing. */
  disk: maybeNested("disk", diskReport),
  /** What the worker said its last clean-up did, or null when it has said nothing (a worker of an older release says none). */
  cleanup: maybeNested("cleanup", cleanupReport),
});
export type DeviceToken = Type<typeof deviceToken>;

// --- labelling and calibration ---

/** One thing a model judge said, offered to a person to say whether it was right. */
export const labelItem = object({
  kind: word("kind", labelKinds),
  id: str("id"),
  /** The lens, or `completeness`, or the skill judgement, that said it. */
  judge: str("judge"),
  judgeCall: word("judge_call", calls),
  repository: str("repository"),
  ticket: num("ticket"),
  model: maybeStr("model"),
  version: maybeStr("version"),
  summary: str(["shown", "summary"]),
  details: many(["shown", "details"], object({ label: str("label"), text: str("text") })),
});
export type LabelItem = Type<typeof labelItem>;

/** The next thing to label, with how many are labelled and how many are left. */
export const labelQueue = object({
  item: maybeNested("item", labelItem),
  labelled: num("labelled"),
  remaining: num("remaining"),
});
export type LabelQueue = Type<typeof labelQueue>;

/** How a judge's calls compare with a person's, over a sample of the stated size. Shares are of the sample; null where there is no sample. */
const agreementShape = {
  n: num("n"),
  agreement: maybeNum("agreement"),
  falsePass: maybeNum("false_pass"),
  falseFail: maybeNum("false_fail"),
  /** Whether the sample is as large as the setting asks for. */
  enough: bool("enough"),
  belowThreshold: bool("below_threshold"),
};
export const agreement = object(agreementShape);
export type Agreement = Type<typeof agreement>;

/** One judge's figures, again for each model and release, and how often the same input was judged differently. */
export const judgeCalibration = object({
  ...agreementShape,
  judge: str("judge"),
  byVersion: many("by_version", object({ ...agreementShape, model: maybeStr("model"), version: maybeStr("version") })),
  flip: nested("flip", object({ inputs: num("inputs"), flipped: num("flipped"), rate: maybeNum("rate"), deliberate: num("deliberate") })),
});
export type JudgeCalibration = Type<typeof judgeCalibration>;

/** Every judge's calibration, and the thresholds that flag one. */
export const calibration = object({
  judges: many("judges", judgeCalibration),
  minAgreement: num(["thresholds", "min_agreement"]),
  minSample: num(["thresholds", "min_sample"]),
});
export type Calibration = Type<typeof calibration>;

// --- what was spent, and how work came out ---

export const spendDay = object({ day: str("day"), totals: spent("totals") });
export type SpendDay = Type<typeof spendDay>;

/** One day of what every repository spent: in all, by repository and by kind of step, with how many runs ended on it. */
export const overviewDay = object({
  /** The UTC date the ledger keeps the spend under: "2026-11-20". */
  day: str("day"),
  totals: spent("totals"),
  byRepository: spentBy("by_repository"),
  /** By the ledger's own kinds of step: implementation, review, revision, completeness and gap. */
  byKind: spentBy("by_kind"),
  runsFinished: num("runs_finished"),
});
export type OverviewDay = Type<typeof overviewDay>;

/** What every repository spent over some days, newest day first as the API gives them; only the days that have spend are there. */
export const spendOverview = object({
  days: many("days", overviewDay),
  /** The same over the whole window: by repository, by kind of step, and in all. */
  repositories: spentBy("repositories"),
  byKind: spentBy("by_kind"),
  totals: spent("totals"),
});
export type SpendOverview = Type<typeof spendOverview>;

/**
 * What the tickets whose pull request merged in a window spent, as the control plane worked it out
 * from the ledger: each counted once, `known` of the `merged` having a dollar spend, and the
 * figures of those; null when none has one.
 */
export const mergedTickets = object({
  days: num("days"),
  merged: num("merged"),
  known: num("known"),
  usd: maybeNested("usd", object({ total: num("total"), mean: num("mean"), median: num("median") })),
});
export type MergedTickets = Type<typeof mergedTickets>;

/** What a measure came to for the tickets it is known for, and how many it is not known for. */
export const stat = object({ known: num("known"), unknown: num("unknown"), mean: maybeNum("mean"), median: maybeNum("median") });
export type Stat = Type<typeof stat>;

/** How the tickets of a group came out of the judgement after their pull request merged. */
export const postMerge = object({
  met: num("met"),
  notMet: num("not_met"),
  owed: num("owed"),
  other: num("other"),
  unjudged: num("unjudged"),
  /** Met over every judgement made, or null when none was. */
  rate: maybeNum("rate"),
});
export type PostMerge = Type<typeof postMerge>;

const bandsOf = <T extends string>(wire: string, bands: readonly T[]) =>
  field<Readonly<Record<T, number>>>(wire, (value) => {
    const found = fields(value);
    return Object.fromEntries(bands.map((band) => [band, count(found[band])])) as Record<T, number>;
  });

/** What came after the merged tickets of a row: how many are known and how many are not, and over the known the count of each kind and how many had at least one. A ticket not known is never counted as having none. */
export const rowLaterFixes = object({
  known: num("known"),
  unknown: num("unknown"),
  /** Merged tickets left out of the count above because their change merged onto a base whose checks were already red. */
  leftOut: num("left_out"),
  revert: num("revert"),
  followUpTicket: num("follow_up_ticket"),
  /** Fixes a person made to the code the change touched, within the window after the merge. */
  personFix: num("person_fix"),
  /** How many of the known tickets had at least one of the three. */
  withAny: num("with_any"),
});
export type RowLaterFixes = Type<typeof rowLaterFixes>;

/** The state of the default branch's checks at the base the merged tickets of a row went onto. An unknown base is counted as unknown, never as green; the red ones are left out of the failure comparison. */
export const rowBaseChecks = object({
  green: num("green"),
  red: num("red"),
  unknown: num("unknown"),
  leftOut: num("left_out"),
});
export type RowBaseChecks = Type<typeof rowBaseChecks>;

/** Whether any repository is read for later fixes, which, and for how many days after a merge a person's commit counts as a fix of it. */
export const laterFixesStatus = object({
  status: word("status", ["measured", "not_read"] as const),
  windowDays: num("window_days"),
  repositories: manyText("repositories"),
});
export type LaterFixesStatus = Type<typeof laterFixesStatus>;

export const outcomeRow = object({
  name: str("name"),
  /** The sample: how many tickets are in the group. */
  tickets: num("tickets"),
  delivery: nested(
    "delivery",
    object({
      delivered: num("delivered"),
      notDelivered: num("not_delivered"),
      open: num("open"),
      /** Delivered over what was decided, or null when nothing was. */
      rate: maybeNum("rate"),
    }),
  ),
  reviewRounds: nested("review_rounds", stat),
  rework: nested("rework", stat),
  costUsd: nested("cost_usd", stat),
  hoursToMerge: nested("hours_to_merge", stat),
  postMerge: nested("post_merge", postMerge),
  changeSizes: bandsOf("change_sizes", CHANGE_SIZES),
  ticketSizes: bandsOf("ticket_sizes", TICKET_SIZES),
  laterFixes: nested("later_fixes", rowLaterFixes),
  baseChecks: nested("base_checks", rowBaseChecks),
});
export type OutcomeRow = Type<typeof outcomeRow>;

/** The words the control plane gives for what each band of a size is. */
const bandWords = (wire: string) => field<Readonly<Record<string, string>>>(wire, (value) => Object.fromEntries(Object.entries(fields(value)).map(([band, said]) => [band, text(said)] as const)));

/** What the bands of a size are, in words the control plane gives, so that the page states what it was told. */
export const bands = object({ change: bandWords("change"), ticket: bandWords("ticket") });
export type Bands = Type<typeof bands>;

export const outcomeReport = object({
  group: word("group", OUTCOME_GROUPS),
  days: num("days"),
  /** The distinct tickets in the report: a ticket is under each skill, lens or model it had, so the groups may add up to more. */
  tickets: num("tickets"),
  /** How many tickets are left out of the failure comparison because their change merged onto a red base. */
  leftOutForRedBase: num("left_out_for_red_base"),
  changeSize: maybeWord(["filters", "change_size"], CHANGE_SIZES),
  ticketSize: maybeWord(["filters", "ticket_size"], TICKET_SIZES),
  bands: nested("bands", bands),
  all: nested("all", outcomeRow),
  groups: many("groups", outcomeRow),
  /** Whether what was fixed after a merge is read, and where. */
  laterFixes: nested("later_fixes", laterFixesStatus),
});
export type OutcomeReport = Type<typeof outcomeReport>;

// --- reviewing ---

/** Where a finding is: a file, and the line when the lens gave one. */
export const place = object({ path: str("path"), line: maybeNum("line") });
export type Place = Type<typeof place>;

/** One finding a lens made, and whether the lens still makes it. */
export const lensFinding = object({
  title: str("title"),
  severity: maybeStr("severity"),
  blocking: isTrue("blocking"),
  state: word("state", ["resolved", "remaining"] as const),
  location: maybeNested("location", place),
  evidence: maybeStr("evidence"),
  /** What the lens asked to be changed. */
  revision: maybeStr("revision"),
  /** The round of this lens's reviews that first raised it, counted from 1. */
  raisedRound: num("raised_round"),
  /** Every round of this lens's reviews that made it. */
  rounds: manyNum("rounds"),
  /** The round that no longer made it, or null while it is still there. */
  fixedRound: maybeNum("fixed_round"),
  /** The comment on the pull request that the review was posted as, or null when it was not posted. */
  commentUrl: link("comment_url"),
});
export type LensFinding = Type<typeof lensFinding>;

/** What a ticket's reviewing came to under one lens. */
export const lensEffort = object({
  lens: str("lens"),
  reviews: num("reviews"),
  found: num("found"),
  resolved: num("resolved"),
  remaining: num("remaining"),
  findings: many("findings", lensFinding),
});
export type LensEffort = Type<typeof lensEffort>;

/** How much reviewing a ticket needed. */
export const reviewEffort = object({
  localRounds: num("local_rounds"),
  reviews: num("reviews"),
  revisions: num("revisions"),
  lenses: many("lenses", lensEffort),
});
export type ReviewEffort = Type<typeof reviewEffort>;

/** What prompted a verdict: the merge of a pull request, the schedule, a person approving again, the tickets under an epic being judged, or nothing the control plane recorded. */
export const verdictTrigger = variants("kind", {
  merged: object({ pullRequest: maybeStr("pullRequest") }),
  scheduled: object({}),
  reapproved: object({}),
  rolled_up: object({}),
  landed_elsewhere: object({ pullRequest: maybeStr("pullRequest") }),
  unknown: object({}),
});
export type VerdictTrigger = Type<typeof verdictTrigger>;

// --- the service levels, the alerts and a ticket's trace ---

/** One ticket an indicator points at, and why. */
export const sloTicket = object({ repository: str("repository"), number: num("number"), why: str("why") });
export type SloTicket = Type<typeof sloTicket>;

/** What an objective allows of the bad thing over the window, and how much of it is used. */
export const sloBudget = object({
  allowed: num("allowed"),
  used: num("used"),
  remaining: num("remaining"),
  /** One while untouched, zero once spent, below zero once burnt. */
  remainingShare: num("remaining_share"),
  unit: str("unit"),
});
export type SloBudget = Type<typeof sloBudget>;

/** One service-level indicator over the window: what it measures, its objective, and where its budget stands. */
export const sloIndicator = object({
  key: str("key"),
  name: str("name"),
  measures: str("measures"),
  objective: str("objective"),
  cannotKnow: str("cannot_know"),
  status: word("status", sloStatuses),
  /** Why no figure is shown, or null when there is one. */
  unknown: maybeStr("unknown"),
  value: maybeNum("value"),
  sample: num("sample"),
  sampleUnit: str("sample_unit"),
  budget: maybeNested("budget", sloBudget),
  lookAt: manyText("look_at"),
  tickets: many("tickets", sloTicket),
  /** Worker seconds wasted, by cause, for the indicator that divides by cause; null for any other. */
  causes: field<Totals | null>(
    "causes",
    (value) => (value === undefined ? null : totals(value)),
    (causes) => causes ?? undefined,
  ),
});
export type SloIndicator = Type<typeof sloIndicator>;

export const sloReport = object({
  from: str("from"),
  to: str("to"),
  windowDays: num("window_days"),
  minSample: num("min_sample"),
  indicators: many("indicators", sloIndicator),
});
export type SloReport = Type<typeof sloReport>;

/** A condition of the control plane that is true now, and where to read what to do about it. */
export const alert = object({
  key: str("key"),
  name: str("name"),
  /** What was seen, in words. */
  detail: str("detail"),
  /** Where the runbook is, from the repository's root. */
  runbook: str("runbook"),
});
export type Alert = Type<typeof alert>;

/** What a span says of itself: a text, a number, a flag or a list of them. */
export type TraceValue = string | number | boolean | readonly (string | number)[];

function traceValue(value: unknown): TraceValue {
  if (typeof value === "string" || typeof value === "number" || typeof value === "boolean") return value;
  if (Array.isArray(value)) return value.map((item) => (typeof item === "number" ? item : text(item)));
  return text(value);
}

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

// A span holds spans, so its type is written out and the description is held to it.
export const traceSpan: Schema<TraceSpan> = object({
  id: str("id"),
  parentId: maybeStr("parent_id"),
  name: str("name"),
  kind: str("kind"),
  start: str("start"),
  end: str("end"),
  status: str("status"),
  statusMessage: maybeStr("status_message"),
  attributes: field<Readonly<Record<string, TraceValue>>>("attributes", (value) =>
    Object.fromEntries(Object.entries(fields(value)).map(([key, each]) => [key, traceValue(each)])),
  ),
  children: field<readonly TraceSpan[]>(
    "children",
    (value) => list(value).map((child) => traceSpan.read(child)),
    (children) => children.map((child) => traceSpan.write(child)),
  ),
});

/** A span a diagnosis rests on. */
export const cite = object({ id: str("id"), name: str("name") });
export type Cite = Type<typeof cite>;

/** Where a ticket stands, said by a table of rules from its trace, with the spans each rests on. */
export const diagnosis = object({
  category: str("category"),
  rule: maybeNum("rule"),
  said: str("said"),
  cites: many("cites", cite),
});
export type Diagnosis = Type<typeof diagnosis>;

/** A ticket's whole life as one tree, built from what the control plane keeps, and what it keeps no record of. */
export const ticketTrace = object({
  traceId: str("trace_id"),
  root: nested("root", traceSpan),
  notRecorded: manyText("not_recorded"),
  diagnosis: nested("diagnosis", diagnosis),
});
export type TicketTrace = Type<typeof ticketTrace>;

/** One field two attempts recorded, as lines for each. */
export const diffRow = object({ field: str("field"), label: str("label"), a: manyText("a"), b: manyText("b") });
export type DiffRow = Type<typeof diffRow>;

const attempt = object({ id: str("id"), kind: str("kind"), state: str("state") });

/** What two attempts of a ticket recorded differently, and what the same. */
export const attemptDiff = object({
  a: nested("a", attempt),
  b: nested("b", attempt),
  differences: many("differences", diffRow),
  same: many("same", object({ field: str("field"), label: str("label") })),
});
export type AttemptDiff = Type<typeof attemptDiff>;

// --- the fleet ---

/** What the model says `slots` slots would do, as of now. A figure it has no records for is null. */
export const fleetPrediction = object({
  slots: num("slots"),
  limit: num("limit"),
  arrivalsPerDay: num("arrivals_per_day"),
  admittedPerDay: num("admitted_per_day"),
  capacityPerDay: num("capacity_per_day"),
  runsPerDay: num("runs_per_day"),
  busySlots: num("busy_slots"),
  runSeconds: num("run_seconds"),
  utilisation: num("utilisation"),
  stable: isTrue("stable"),
  backlogGrowthPerDay: num("backlog_growth_per_day"),
  meanWaitSeconds: maybeNum("mean_wait_seconds"),
  costPerDay: maybeNum("cost_per_day"),
  ticketsPerDay: maybeNum("tickets_per_day"),
  costPerTicket: maybeNum("cost_per_ticket"),
  /** More slots than the records show runs sharing the machine, so what sharing costs is carried past what was seen. */
  extrapolated: isTrue("extrapolated"),
});
export type FleetPrediction = Type<typeof fleetPrediction>;

/** One thing that may stop more being done, with the figure behind it. A ceiling is runs a day; null for what is not a ceiling or is not known. */
export const fleetConstraint = object({ name: str("name"), ceiling: maybeNum("ceiling"), figure: str("figure") });
export type FleetConstraint = Type<typeof fleetConstraint>;

export const fleetConstraints = object({
  all: many("all", fleetConstraint),
  binds: maybeStr("binds"),
  next: maybeStr("next"),
  budgetBinds: isTrue("budget_binds"),
});
export type FleetConstraints = Type<typeof fleetConstraints>;

/** What the model took from the records. */
export const fleetFacts = object({
  runs: num("runs"),
  arrivalsPerDay: num("arrivals_per_day"),
  baseSeconds: num("base_seconds"),
  meanSeconds: num("mean_seconds"),
  slowdown: num("slowdown"),
  slowdownMeasured: field(["slowdown_basis", "measured"], (value) => value === true),
  slowdownWhy: str(["slowdown_basis", "why"]),
  failureShare: num("failure_share"),
  wastedShare: num("wasted_share"),
  usdPerRun: maybeNum("usd_per_run"),
  runsPerTicket: maybeNum("runs_per_ticket"),
  cycleDays: maybeNum("cycle_days"),
  deliveredTickets: num("delivered_tickets"),
  busySlots: num("busy_slots"),
});
export type FleetFacts = Type<typeof fleetFacts>;

/** Why nothing is predicted: how many records there were, and how many it needs. */
export const fleetRefusal = object({ reason: str("reason"), sample: num("sample"), needed: num("needed") });
export type FleetRefusal = Type<typeof fleetRefusal>;

/** What was predicted of a figure, what happened, and the error as a share of what happened; null where either is not known. */
export const fleetError = object({ predicted: maybeNum("predicted"), actual: maybeNum("actual"), error: maybeNum("error") });
export type FleetError = Type<typeof fleetError>;

/** The error of one figure of a cut, which the cut has only where something was predicted. */
const cutError = (name: string) =>
  field<FleetError | null>(
    "errors",
    (value) => {
      const errors = maybeFields(value);
      return errors && fleetError.read(errors[name]);
    },
    (figure) => (figure === null ? null : { [name]: fleetError.write(figure) }),
  );

export const fleetCut = object({
  cut: str("cut"),
  ends: str("ends"),
  slots: num("slots"),
  refused: maybeNested("refused", fleetRefusal),
  runsPerDay: cutError("runs_per_day"),
  costPerDay: cutError("cost_per_day"),
  ticketsPerDay: cutError("tickets_per_day"),
  meanWaitSeconds: cutError("mean_wait_seconds"),
});
export type FleetCut = Type<typeof fleetCut>;

export const fleetBacktest = object({
  cuts: many("cuts", fleetCut),
  meanAbsError: maybeNum("mean_abs_error"),
  measured: num("measured"),
});
export type FleetBacktest = Type<typeof fleetBacktest>;

export const fleetReport = object({
  to: str("to"),
  slots: num("slots"),
  limit: num("limit"),
  windowDays: num("window_days"),
  horizonDays: num("horizon_days"),
  minRuns: num("min_runs"),
  observed: nested(
    "observed",
    object({ days: num("days"), runs: num("runs"), arrivals: num("arrivals"), deliveredTickets: num("delivered_tickets") }),
  ),
  prediction: maybeNested("prediction", fleetPrediction),
  refused: maybeNested("refused", fleetRefusal),
  model: maybeNested("model", fleetFacts),
  constraints: maybeNested("constraints", fleetConstraints),
  backtest: nested("backtest", fleetBacktest),
});
export type FleetReport = Type<typeof fleetReport>;
