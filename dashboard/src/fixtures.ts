import type { Alert, AttemptDiff, Client, TicketTrace, TraceSpan, DeviceToken, Gate, OutcomeReport, OutcomeRow, ReviewEffort, Stat, Verdict, Question, RunDetail, ReplyResult, Provenance, RunSpend, SpendDay, FleetReport, SloReport, SpendOverview, MergedTickets, TicketDetail, TicketSummary } from "./api";

/** What a run kept before it was recorded what ran it carries. */
export const unknownProvenance: Provenance = { controlPlane: { known: false }, executor: { known: false } };

/** What a run that spent nothing carries: zeros, so that a reader never has to test for absence. */
export const noSpend: RunSpend = {
  usd: 0,
  tokens: 0,
  tokensByKind: { input: 0, output: 0, cacheCreation: 0, cacheRead: 0 },
  running: false,
};

export const summary: TicketSummary = {
  repository: "erinversfeldcodes/gazebolang",
  number: 12,
  title: "Teach the parser about guards",
  workloads: 2,
  settledAt: null,
  latest: { id: "w-2", state: "running", kind: "review", at: "2026-11-20T10:00:00Z" },
  waiting: null,
  pullRequest: null,
  runs: [
    { kind: "implementation", state: "running", lens: null, at: "2026-11-19T09:00:00Z", failedGate: null, verdict: null },
  ],
  spendUsd: 1.5,
  needs: null,
  held: null,
  stalled: null,
  approvedAt: "2026-11-19T08:59:00Z",
  mergedAt: null,
};

export const detail: TicketDetail = {
  repository: "erinversfeldcodes/gazebolang",
  number: 12,
  title: "Teach the parser about guards",
  url: "https://github.com/erinversfeldcodes/gazebolang/issues/12",
  pullRequest: null,
  approvedAt: "2026-11-19T08:59:00Z",
  mergedAt: null,
  needs: null,
  paths: [],
  held: null,
  stalled: null,
  followUps: [],
  workloads: [
    {
      id: "w-1",
      kind: "implementation",
      state: "completed",
      approvedBy: "octocat",
      createdAt: "2026-11-19T09:00:00Z",
      startedAt: "2026-11-19T09:01:00Z",
      finishedAt: "2026-11-19T09:30:00Z",
      trigger: null,
      pushed: { sha: "882cbda4f0e1d2c3b4a5968778695a4b3c2d1e0f", url: "https://github.com/erinversfeldcodes/gazebolang/commit/882cbda4f0e1d2c3b4a5968778695a4b3c2d1e0f" },
      branch: { name: "heph/12-guards", url: "https://github.com/erinversfeldcodes/gazebolang/tree/heph/12-guards" },
      failedGate: null,
      worker: "mac-studio",
      did: "Changed the code, pushed 882cbda and opened pull request #14.",
      spend: { usd: 1.25, tokens: 10345, tokensByKind: { input: 345, output: 1000, cacheCreation: 2000, cacheRead: 7000 }, running: false },
      provenance: {
        controlPlane: { known: true, commit: "8c772bf", commitTime: "2026-11-18T16:00:00Z", athenaeumRef: "v0.26.1" },
        executor: { known: true, athenaeumTag: "v0.26.1", athenaeumCommit: "a".repeat(40), commit: "8c772bf", commitTime: "2026-11-18T17:00:00Z", skills: ["baseline"], lenses: [], releaseUrl: "https://github.com/erinversfeldcodes/athenaeum/releases/tag/v0.26.1", skillFiles: [{ name: "baseline", sha256: "f00dfeed".repeat(8), use: "loaded", url: "https://github.com/erinversfeldcodes/athenaeum/blob/v0.26.1/skills/baseline/SKILL.md", judgement: null }] },
      },
    },
    {
      id: "w-2",
      kind: "review",
      lens: "spec",
      state: "running",
      approvedBy: null,
      createdAt: "2026-11-20T10:00:00Z",
      startedAt: "2026-11-20T10:00:05Z",
      finishedAt: null,
      trigger: null,
      pushed: null,
      branch: null,
      failedGate: null,
      worker: null,
      did: null,
      spend: { usd: 0.25, tokens: 2000, tokensByKind: { input: 100, output: 100, cacheCreation: 300, cacheRead: 1500 }, running: true },
      provenance: {
        controlPlane: { known: true, commit: "8c772bf", commitTime: "2026-11-18T16:00:00Z", athenaeumRef: "v0.26.1" },
        executor: { known: true, athenaeumTag: "v0.26.1", athenaeumCommit: "a".repeat(40), commit: "8c772bf", commitTime: "2026-11-18T17:00:00Z", skills: ["review"], lenses: ["security"], releaseUrl: "https://github.com/erinversfeldcodes/athenaeum/releases/tag/v0.26.1", skillFiles: [] },
      },
    },
  ],
  spend: {
    totals: { usd: 1.5, tokens: 12345 },
    byKind: { implementation: { usd: 1.25 }, review: { usd: 0.25 } },
    workloads: 2,
  },
};

export const question: Question = {
  workload: "w-3",
  repository: "erinversfeldcodes/gazebolang",
  ticket: 12,
  title: "Teach the parser about guards",
  question: "Which database should the guards be stored in?",
  askedAt: "2026-11-20T11:00:00Z",
  earlierAnswer: null,
  about: "Guards survive a restart",
  recommended: "Use Postgres, because the rest of the state is there.",
};

export const runDetail: RunDetail = {
  id: "w-2",
  repository: "erinversfeldcodes/gazebolang",
  ticket: 12,
  kind: "review",
  state: "running",
  startedAt: "2026-11-20T10:00:05Z",
  finishedAt: null,
  did: null,
  branch: null,
  failedGate: null,
  agent: { runtime: "claude_code", sessionId: null, container: null },
  interactiveSessions: [],
  contextUse: null,
  refused: [],
  actionJudgements: [],
  subagentsStarted: 0,
  reached: [],
};

export const replied: ReplyResult = { commented: true, approved: true, error: null };

export const days: SpendDay[] = [
  { day: "2026-11-20", totals: { usd: 0.25, tokens: 2000 } },
  { day: "2026-11-19", totals: { usd: 1.25, tokens: 10345 } },
];

/** What every repository spent on two days, a fifth of it on review, as the overview says it. */
export const overview: SpendOverview = {
  days: [
    {
      day: "2026-11-20",
      totals: { usd: 0.25, tokens: 2000 },
      byRepository: { "erinversfeldcodes/gazebolang": { usd: 0.25, tokens: 2000 } },
      byKind: { implementation: { usd: 0.2, tokens: 1600 }, review: { usd: 0.05, tokens: 400 } },
      runsFinished: 1,
    },
    {
      day: "2026-11-19",
      totals: { usd: 1.25, tokens: 10345 },
      byRepository: { "erinversfeldcodes/gazebolang": { usd: 1.25, tokens: 10345 } },
      byKind: { implementation: { usd: 1, tokens: 8276 }, review: { usd: 0.25, tokens: 2069 } },
      runsFinished: 2,
    },
  ],
  repositories: { "erinversfeldcodes/gazebolang": { usd: 1.5, tokens: 12345 } },
  byKind: { implementation: { usd: 1.2, tokens: 9876 }, review: { usd: 0.3, tokens: 2469 } },
  totals: { usd: 1.5, tokens: 12345 },
};

export const mergedTickets: MergedTickets = { days: 14, merged: 1, known: 1, usd: { total: 1.5, mean: 1.5, median: 1.5 } };

export const deviceTokens: DeviceToken[] = [
  {
    id: "t-1",
    name: "laptop",
    createdAt: "2026-11-18T08:00:00Z",
    lastSeenAt: "2026-11-23T09:00:00Z",
    revokedAt: null,
    connected: true,
    running: 2,
    slots: 3,
    disk: null,
    cleanup: null,
  },
  {
    id: "t-2",
    name: "desk",
    createdAt: "2026-11-10T08:00:00Z",
    lastSeenAt: null,
    revokedAt: null,
    connected: false,
    running: 0,
    slots: 1,
    disk: null,
    cleanup: null,
  },
];

export const gates: Gate[] = [
  {
    name: "format",
    outcome: "passed",
    reason: null,
    ciCheck: null,
    durationMs: 40,
    exitCode: 0,
    output: "",
    omittedLines: 0,
  },
  {
    name: "test",
    outcome: "deferred",
    reason: "timed out after 60s",
    ciCheck: "ci / test",
    durationMs: 60000,
    exitCode: null,
    output: null,
    omittedLines: 0,
  },
];

export const verdicts: Verdict[] = [
  {
    workload: "w-9",
    at: "2026-11-21T10:00:00Z",
    verdict: "not_met",
    trigger: { kind: "merged", pullRequest: "58" },
    owed: [],
    couldNotCheck: [],
    writtenVerdict: null,
    changes: null,
    requirements: [
      {
        status: "not_met",
        text: "Guards parse",
        evidenceKind: "test",
        evidence: "no test covers guards",
        gap: "Nothing tests a guard on a function.",
        settledBy: "evidence",
        writtenStatus: null,
      },
      {
        status: "met",
        text: "Existing parsers are unchanged",
        evidenceKind: "observed",
        evidence: "suite passes on main",
        gap: null,
        settledBy: "evidence",
        writtenStatus: null,
      },
    ],
  },
  {
    workload: "w-10",
    at: "2026-11-22T10:00:00Z",
    verdict: "met",
    trigger: { kind: "scheduled" },
    owed: [],
    couldNotCheck: [],
    writtenVerdict: null,
    changes: [
      { text: "Guards parse", change: "newly_met" },
      { text: "Existing parsers are unchanged", change: "unchanged_met" },
    ],
    requirements: [
      {
        status: "met",
        text: "Guards parse",
        evidenceKind: "test",
        evidence: "guards_test passes",
        gap: null,
        settledBy: "evidence",
        writtenStatus: null,
      },
      {
        status: "met",
        text: "Existing parsers are unchanged",
        evidenceKind: "observed",
        evidence: "suite passes on main",
        gap: null,
        settledBy: "evidence",
        writtenStatus: null,
      },
    ],
  },
];

export const reviewEffort: ReviewEffort = {
  localRounds: 2,
  reviews: 3,
  revisions: 1,
  lenses: [
    // A lens that read the ticket and found nothing.
    { lens: "system", reviews: 1, found: 0, resolved: 0, remaining: 0, findings: [] },
    {
      lens: "security",
      reviews: 2,
      found: 2,
      resolved: 1,
      remaining: 1,
      findings: [
        {
          title: "leaks a key",
          severity: "high",
          blocking: true,
          state: "resolved",
          location: { path: "lib/a.ex", line: 12 },
          evidence: "the key is logged",
          revision: "stop logging it",
          raisedRound: 1,
          rounds: [1],
          fixedRound: 2,
          commentUrl: "https://github.com/erinversfeldcodes/gazebolang/pull/14#issuecomment-1",
        },
        {
          title: "naming",
          severity: "low",
          blocking: false,
          state: "remaining",
          location: null,
          evidence: null,
          revision: null,
          raisedRound: 1,
          rounds: [1, 2],
          fixedRound: null,
          commentUrl: "https://github.com/erinversfeldcodes/gazebolang/pull/14#issuecomment-1",
        },
      ],
    },
  ],
};


/** The service levels: one budget burnt with tickets to look at, one burnt by cause, one within budget, one unknown, one within budget in dollars. */
const traceSpan = (over: Partial<TraceSpan> & Pick<TraceSpan, "id" | "name" | "kind">): TraceSpan => ({
  parentId: null,
  start: "2026-11-19T09:00:00Z",
  end: "2026-11-19T09:30:00Z",
  status: "unset",
  statusMessage: null,
  attributes: {},
  children: [],
  ...over,
});

/** The fixture ticket's trace: approved, one implementation that completed, and a review of it that is running. */
export const trace: TicketTrace = {
  traceId: "0123456789abcdef0123456789abcdef",
  root: traceSpan({
    id: "s-root",
    name: "ticket erinversfeldcodes/gazebolang#12",
    kind: "ticket",
    children: [
      traceSpan({
        id: "s-approval",
        parentId: "s-root",
        name: "approved by octocat",
        kind: "approval",
        start: "2026-11-19T08:59:00Z",
        end: "2026-11-19T08:59:00Z",
        children: [
          traceSpan({
            id: "s-w1",
            parentId: "s-approval",
            name: "implementation",
            kind: "run",
            start: "2026-11-19T09:01:00Z",
            end: "2026-11-19T09:30:00Z",
            status: "ok",
            attributes: {
              "heph.workload.id": "w-1",
              "heph.workload.kind": "implementation",
              "heph.workload.state": "completed",
              "heph.cause.kind": "approved",
              "heph.cause.approved_by": "octocat",
              "heph.cost.unit": ["usd"],
              "heph.cost.amount": [0.5],
            },
            children: [
              traceSpan({
                id: "s-w2",
                parentId: "s-w1",
                name: "review",
                kind: "run",
                start: "2026-11-20T10:00:05Z",
                end: "2026-11-20T10:00:05Z",
                attributes: {
                  "heph.workload.id": "w-2",
                  "heph.workload.kind": "review",
                  "heph.workload.state": "running",
                  "heph.cause.kind": "change_ready",
                },
              }),
            ],
          }),
        ],
      }),
    ],
  }),
  notRecorded: [
    "webhook deliveries: only an id and the time received are kept, not what a delivery was about or which ticket it concerned",
    "check runs: only the pull request's latest state of its checks is kept, not each run or when it ended",
  ],
  diagnosis: {
    category: "none",
    rule: 8,
    said: "The latest run, a review run, did not go wrong.",
    cites: [{ id: "s-w2", name: "review" }],
  },
};

/** What the fixture ticket's two runs recorded differently. */
export const attemptDiff: AttemptDiff = {
  a: { id: "w-1", kind: "implementation", state: "completed" },
  b: { id: "w-2", kind: "review", state: "running" },
  differences: [
    { field: "state", label: "How it ended", a: ["completed"], b: ["running"] },
    { field: "models_answered", label: "The model or models that answered", a: ["claude-opus-4"], b: [] },
  ],
  same: [{ field: "ticket_text", label: "The ticket's text, as a hash" }],
};

export const alerts: readonly Alert[] = [
  {
    key: "workers_absent",
    name: "Workers absent",
    detail: "2 workloads have waited more than 15 minutes and no executor of erinversfeldcodes has been there lately",
    runbook: "docs/runbooks/workers-absent.md",
  },
];

export const slo: SloReport = {
  from: "2026-11-07T12:00:00Z",
  to: "2026-12-05T12:00:00Z",
  windowDays: 28,
  minSample: 5,
  indicators: [
    {
      key: "delivery",
      name: "Runs delivering",
      measures: "The share of runs that make a change and end for a reason of the work that completed.",
      objective: "At least 80% of those runs deliver.",
      cannotKnow: "A run that completed is counted as delivering though its change may later be rejected.",
      status: "burnt",
      unknown: null,
      value: 0.727,
      sample: 11,
      sampleUnit: "runs",
      budget: { allowed: 2.2, used: 3, remaining: -0.8, remainingShare: -0.363636, unit: "runs" },
      lookAt: ["3 runs timed out"],
      tickets: [{ repository: "erinversfeldcodes/gazebolang", number: 12, why: "2 runs did not deliver" }],
      causes: null,
    },
    {
      key: "merge",
      name: "Approval to merge",
      measures: "The share of tickets approved in the window that merged within 24 hours.",
      objective: "At least 80% of those tickets merge within 24 hours.",
      cannotKnow: "Approval is read from the first run queued.",
      status: "ok",
      unknown: null,
      value: 0.9,
      sample: 10,
      sampleUnit: "tickets",
      budget: { allowed: 2, used: 1, remaining: 1, remainingShare: 0.5, unit: "tickets" },
      lookAt: [],
      tickets: [],
      causes: null,
    },
    {
      key: "waste",
      name: "Worker time wasted",
      measures: "The share of the time workers spent on runs that did not end well.",
      objective: "No more than 35% of worker time is wasted.",
      cannotKnow: "Time in a run that went on to succeed is counted as not wasted.",
      status: "burnt",
      unknown: null,
      value: 0.4,
      sample: 8,
      sampleUnit: "runs",
      budget: { allowed: 6300, used: 7200, remaining: -900, remainingShare: -0.142857, unit: "seconds" },
      lookAt: ["the largest cause is timed out: 1.0 hours of 5.0 hours of worker time"],
      tickets: [],
      causes: { "timed out": 3600, lost: 1800, failed: 900, cancelled: 900 },
    },
    {
      key: "availability",
      name: "Control plane availability",
      measures: "The share of five-minute marks present.",
      objective: "At least 99% of marks are present.",
      cannotKnow: "This is seen from inside: a control plane that ran but could not be reached from outside counts as available.",
      status: "unknown",
      unknown: "the control plane has been watched for 5 hours in this window and a day is needed to say",
      value: null,
      sample: 0,
      sampleUnit: "marks",
      budget: null,
      lookAt: [],
      tickets: [],
      causes: null,
    },
    {
      key: "spend",
      name: "Spend for each ticket delivered",
      measures: "The dollars in the ledger over the tickets whose pull request merged.",
      objective: "No more than $10.00 for each ticket delivered.",
      cannotKnow: "Only dollars are counted.",
      status: "ok",
      unknown: null,
      value: 6.5,
      sample: 10,
      sampleUnit: "tickets",
      budget: { allowed: 100, used: 65, remaining: 35, remainingShare: 0.35, unit: "usd" },
      lookAt: ["$65.00 was spent over 10 tickets delivered, against $100.00 allowed"],
      tickets: [],
      causes: null,
    },
  ],
};

const cutErrors = {
  runsPerDay: { predicted: 8.2, actual: 8, error: 0.025 },
  costPerDay: { predicted: 12.3, actual: 12, error: 0.025 },
  ticketsPerDay: { predicted: null, actual: 0.7, error: null },
  meanWaitSeconds: { predicted: 90, actual: 0, error: null },
} as const;

/** What the fleet model says for 2 slots: a prediction with its back-test, one earlier moment too thin to predict. */
export const fleet: FleetReport = {
  to: "2026-12-05T12:00:00Z",
  slots: 2,
  limit: 3,
  windowDays: 14,
  horizonDays: 7,
  minRuns: 20,
  observed: { days: 14, runs: 112, arrivals: 120, deliveredTickets: 6 },
  prediction: {
    slots: 2,
    limit: 3,
    arrivalsPerDay: 8.6,
    admittedPerDay: 8.6,
    capacityPerDay: 46.2,
    runsPerDay: 8.6,
    busySlots: 0.4,
    runSeconds: 3600,
    utilisation: 0.18,
    stable: true,
    backlogGrowthPerDay: 0,
    meanWaitSeconds: 95,
    costPerDay: 12.9,
    ticketsPerDay: 0.6,
    costPerTicket: 21.5,
    extrapolated: false,
  },
  refused: null,
  model: {
    runs: 112,
    arrivalsPerDay: 8.6,
    baseSeconds: 3500,
    meanSeconds: 3600,
    slowdown: 0.1,
    slowdownMeasured: true,
    slowdownWhy: "runs took 10.0% longer for each other run beside them, from runs shared with up to 3.0 at once",
    failureShare: 0.2,
    wastedShare: 0.25,
    usdPerRun: 1.5,
    runsPerTicket: 14,
    cycleDays: 2.5,
    deliveredTickets: 6,
    busySlots: 0.4,
  },
  constraints: {
    all: [
      { name: "slots", ceiling: 46.2, figure: "2 slots at 3850 seconds a run (3500 alone, stretched for sharing) finish at most 46.2 runs a day" },
      { name: "open-ticket limit", ceiling: 25.2, figure: "3 open tickets, each open 2.5 days on average, at 14.0 runs a ticket let through at most 16.8 runs a day" },
      { name: "demand", ceiling: 8.6, figure: "runs were queued at 8.6 a day, so more slots cannot finish more than that unless more work is approved" },
      { name: "failure rate", ceiling: null, figure: "20.0% of runs failed or timed out, and 25.0% of worker time went on them; with none the slots would finish 61.6 runs a day, not 46.2" },
      { name: "budget", ceiling: null, figure: "a ticket costs $21.00 against an objective of $10.00: the budget binds before the slots do" },
    ],
    binds: "demand",
    next: "open-ticket limit",
    budgetBinds: true,
  },
  backtest: {
    cuts: [
      {
        cut: "2026-11-28T12:00:00Z",
        ends: "2026-12-05T12:00:00Z",
        slots: 2,
        refused: null,
        ...cutErrors,
      },
      {
        cut: "2026-11-21T12:00:00Z",
        ends: "2026-11-28T12:00:00Z",
        slots: 1,
        refused: { reason: "9 runs ended in the 14 days read, and at least 20 are needed to predict anything", sample: 9, needed: 20 },
        runsPerDay: null,
        costPerDay: null,
        ticketsPerDay: null,
        meanWaitSeconds: null,
      },
    ],
    meanAbsError: 0.025,
    measured: 2,
  },
};

/** The answer where too few runs were recorded: no prediction, and how few. */
export const fleetThin: FleetReport = {
  ...fleet,
  observed: { days: 14, runs: 7, arrivals: 8, deliveredTickets: 0 },
  prediction: null,
  model: null,
  constraints: null,
  refused: { reason: "7 runs ended in the 14 days read, and at least 20 are needed to predict anything", sample: 7, needed: 20 },
  backtest: { cuts: [], meanAbsError: null, measured: 0 },
};

/** A client whose answers are these fixtures, unless a test says otherwise. */
export function fakeClient(overrides: Partial<Client> = {}): Client {
  return {
    session: async () => ({ login: "octocat" }),
    tickets: async () => [summary],
    queue: async () => [],
    move: async () => ({ ok: true as const, value: null }),
    findings: async () => [],
    markFinding: async () => ({ ok: true as const, value: null }),
    labelQueue: async () => ({ item: null, labelled: 0, remaining: 0 }),
    label: async () => ({ ok: true as const, value: null }),
    calibration: async () => ({ judges: [], minAgreement: 0.8, minSample: 20 }),
    cancel: async () => ({ ok: true as const, value: { state: "cancelled" as const } }),
    schedule: async () => ({ open: 0, limit: 2, inFlight: 0, needsYou: 0 }),
    slo: async () => slo,
    alerts: async () => alerts,
    trace: async () => trace,
    attemptDiff: async () => attemptDiff,
    fleet: async () => fleet,
    ticket: async () => detail,
    spendDays: async () => days,
    spendOverview: async () => overview,
    mergedTickets: async () => mergedTickets,
    outcomes: async () => outcomes,
    question: async () => null,
    questions: async () => [],
    workload: async () => runDetail,
    reply: async () => replied,
    answerHandOver: async () => ({ answered: true, error: null }),
    agentText: async () => ({ account: null, question: null, diagnosis: null, findings: [] }),
    gates: async () => gates,
    verdicts: async () => verdicts,
    reviewEffort: async () => reviewEffort,
    deviceTokens: async () => deviceTokens,
    makeDeviceToken: async (name) => ({
      ok: true,
      value: {
        token: { id: "t-3", name, createdAt: "2026-11-23T10:00:00Z", lastSeenAt: null, revokedAt: null, connected: false, running: 0, slots: 1, disk: null, cleanup: null },
        secret: "heph_secret_once",
      },
    }),
    revokeDeviceToken: async () => ({ ok: true, value: null }),
    ...overrides,
  };
}

const stat = (known: number, unknown: number, mean: number | null, median: number | null): Stat => ({ known, unknown, mean, median });

const outcomeRow = (name: string, tickets: number, rest: Partial<OutcomeRow> = {}): OutcomeRow => ({
  name,
  tickets,
  delivery: { delivered: 8, notDelivered: 2, open: tickets - 10, rate: 0.8 },
  reviewRounds: stat(tickets - 3, 3, 1.5, 1),
  rework: stat(tickets, 0, 0.4, 0),
  costUsd: stat(tickets - 1, 1, 3.25, 2.8),
  hoursToMerge: stat(8, tickets - 8, 5.5, 4.1),
  postMerge: { met: 6, notMet: 1, owed: 0, other: 0, unjudged: 1, rate: 0.857 },
  changeSizes: { small: 5, medium: 4, large: 1, unknown: tickets - 10 },
  ticketSizes: { small: 6, medium: 3, large: 0, epic: 1, unknown: tickets - 10 },
  laterFixes: { known: 12, unknown: 2, leftOut: 1, revert: 1, followUpTicket: 2, personFix: 1, withAny: 3 },
  baseChecks: { green: 10, red: 1, unknown: 3, leftOut: 1 },
  ...rest,
});

/** How work came out by skill: a skill with a sample, one with nothing known of its cost, and the tickets that recorded none. */
export const outcomes: OutcomeReport = {
  group: "skill",
  days: 28,
  tickets: 21,
  leftOutForRedBase: 1,
  changeSize: null,
  ticketSize: null,
  bands: {
    change: {
      measured_by: "lines added plus lines deleted, of the pull request as first opened",
      small: "fewer than 100 lines",
      medium: "100 to 499 lines",
      large: "500 lines or more",
      unknown: "no size was recorded",
    },
    ticket: {
      measured_by: "characters in the ticket's body as it was approved",
      small: "fewer than 1000 characters",
      medium: "1000 to 3999 characters",
      large: "4000 characters or more",
      epic: "the tracker records sub-issues under it, whatever its length",
      unknown: "the body was not recorded",
    },
  },
  all: outcomeRow("all", 21, { changeSizes: { small: 8, medium: 5, large: 2, unknown: 6 }, ticketSizes: { small: 9, medium: 6, large: 1, epic: 2, unknown: 3 } }),
  groups: [
    outcomeRow("tdd", 14),
    outcomeRow("refactor", 5, {
      delivery: { delivered: 0, notDelivered: 0, open: 5, rate: null },
      costUsd: stat(0, 5, null, null),
      hoursToMerge: stat(0, 5, null, null),
      postMerge: { met: 0, notMet: 0, owed: 0, other: 0, unjudged: 0, rate: null },
      laterFixes: { known: 0, unknown: 5, leftOut: 0, revert: 0, followUpTicket: 0, personFix: 0, withAny: 0 },
      baseChecks: { green: 0, red: 0, unknown: 0, leftOut: 0 },
    }),
    outcomeRow("unknown", 3),
  ],
  laterFixes: { status: "measured", windowDays: 14, repositories: ["erinversfeldcodes/gazebolang"] },
};
