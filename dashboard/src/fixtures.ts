import type { Client, DeviceToken, Gate, ReviewEffort, Verdict, Question, RunDetail, ReplyResult, Provenance, RunSpend, SpendDay, SpendOverview, TicketDetail, TicketSummary } from "./api";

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
        executor: { known: true, athenaeumTag: "v0.26.1", athenaeumCommit: "a".repeat(40), commit: "8c772bf", commitTime: "2026-11-18T17:00:00Z", skills: ["baseline"], lenses: [], releaseUrl: "https://github.com/erinversfeldcodes/athenaeum/releases/tag/v0.26.1", skillFiles: [{ name: "baseline", sha256: "f00dfeed".repeat(8), use: "loaded", url: "https://github.com/erinversfeldcodes/athenaeum/blob/v0.26.1/skills/baseline/SKILL.md" }] },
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
    changes: null,
    requirements: [
      {
        status: "not_met",
        text: "Guards parse",
        evidenceKind: "test",
        evidence: "no test covers guards",
        gap: "Nothing tests a guard on a function.",
        settledBy: "evidence",
      },
      {
        status: "met",
        text: "Existing parsers are unchanged",
        evidenceKind: "observed",
        evidence: "suite passes on main",
        gap: null,
        settledBy: "evidence",
      },
    ],
  },
  {
    workload: "w-10",
    at: "2026-11-22T10:00:00Z",
    verdict: "met",
    trigger: { kind: "scheduled" },
    owed: [],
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
      },
      {
        status: "met",
        text: "Existing parsers are unchanged",
        evidenceKind: "observed",
        evidence: "suite passes on main",
        gap: null,
        settledBy: "evidence",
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

/** A client whose answers are these fixtures, unless a test says otherwise. */
export function fakeClient(overrides: Partial<Client> = {}): Client {
  return {
    session: async () => ({ login: "octocat" }),
    tickets: async () => [summary],
    queue: async () => [],
    move: async () => ({ ok: true as const, value: null }),
    findings: async () => [],
    markFinding: async () => ({ ok: true as const, value: null }),
    cancel: async () => ({ ok: true as const, value: { state: "cancelled" as const } }),
    schedule: async () => ({ open: 0, limit: 2, inFlight: 0, needsYou: 0 }),
    ticket: async () => detail,
    spendDays: async () => days,
    spendOverview: async () => overview,
    question: async () => null,
    questions: async () => [],
    workload: async () => runDetail,
    reply: async () => replied,
    agentText: async () => ({ account: null, question: null, diagnosis: null, findings: [] }),
    gates: async () => gates,
    verdicts: async () => verdicts,
    reviewEffort: async () => reviewEffort,
    deviceTokens: async () => deviceTokens,
    makeDeviceToken: async (name) => ({
      ok: true,
      value: {
        token: { id: "t-3", name, createdAt: "2026-11-23T10:00:00Z", lastSeenAt: null, revokedAt: null, connected: false, running: 0, slots: 1 },
        secret: "heph_secret_once",
      },
    }),
    revokeDeviceToken: async () => ({ ok: true, value: null }),
    ...overrides,
  };
}
