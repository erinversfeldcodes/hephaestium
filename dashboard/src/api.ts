// The dashboard reads the control plane's API, and writes a few things: a person's reply to an
// agent's question, their answer to what a pull request was handed over for (the same address as
// a reply), and their own device tokens (making one, revoking one). Every request is a
// GET (through `get`) except those POSTs, which are made through `write` alone, each to the one
// address it has, with the CSRF token the API gave for the session. A person's session is the cookie the browser already holds.
//
// What the API answers is checked as it is read: a body that is not the shape promised is an
// error, never a half-built value for a page to trip over. A workload's `reason` is not read
// at all, since it can carry what an agent said. What an agent said is read from its own route,
// and only when a person asks for it.

import {
  ApiError,
  errorOf,
  fields,
  list,
  maybeText,
  oneOf,
  shapeError,
  text,
  webUrl,
  type Fields,
} from "./schema";
import {
  agentText,
  alert,
  attemptDiff,
  calibration,
  deviceToken,
  finding,
  fleetReport,
  gate,
  labelQueue,
  mergedTickets,
  outcomeReport,
  question,
  queueEntry,
  requirementChanges,
  reviewEffort,
  runDetail,
  schedule,
  session,
  sloReport,
  spendDay,
  spendOverview,
  ticketDetail,
  ticketSummary,
  ticketTrace,
  verdictTrigger,
  type AgentText,
  type Alert,
  type AttemptDiff,
  type Calibration,
  type Call,
  type ChangeSize,
  type DeviceToken,
  type Finding,
  type FleetReport,
  type Gate,
  type HandOverAnswerWord,
  type LabelKind,
  type LabelQueue,
  type MergedTickets,
  type OutcomeGroup,
  type OutcomeReport,
  type QueueEntry,
  type Question,
  type RequirementChange,
  type ReviewEffort,
  type RunDetail,
  type Schedule,
  type Session,
  type SloReport,
  type SpendDay,
  type SpendOverview,
  type TicketDetail,
  type TicketSize,
  type TicketSummary,
  type TicketTrace,
  type VerdictTrigger,
} from "./shapes";

export { ApiError, webUrl };
export { CHANGE_SIZES, OUTCOME_GROUPS, TICKET_SIZES } from "./shapes";
export type * from "./shapes";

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

/** What a report is narrowed to, so that like is compared with like. */
export interface OutcomeFilters {
  readonly changeSize: ChangeSize | null;
  readonly ticketSize: TicketSize | null;
}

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
  /** What the judge wrote, where the control plane reads the requirement as something else (not met, for one it could not check). */
  readonly writtenStatus: string | null;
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
  /** What the judge could not read or run, so that a requirement that rests on it is not checked. */
  readonly couldNotCheck: readonly string[];
  /** What the judge wrote as the verdict, where the control plane reads it as something else; null where it read it as written. */
  readonly writtenVerdict: string | null;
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

/** What an answer to a hand-over did: `answered` is whether it was kept, `error` the API's own wording for why not. */
export interface HandOverResult {
  readonly answered: boolean;
  readonly error: string | null;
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
  /**
   * Answer what a pull request was handed over for, as the signed-in person: `confirm` (the
   * explanation is right) or `wrong` (it is not; the reason is what the run is told). Never
   * raises for a refusal.
   */
  answerHandOver(repository: string, number: number, answer: HandOverAnswerWord, reason: string): Promise<HandOverResult>;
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

    // The same address and the same session as an answer to a question: the body says which it is.
    async answerHandOver(repository, number, answer, reason) {
      const token = await csrfToken();
      if (token === null) return handOverNotSent("Your session cannot make this answer: sign in again.");
      const response = await fetcher(`/api/tickets/${repository}/${number}/reply`, {
        method: "POST",
        credentials: "same-origin",
        headers: { "content-type": "application/json", "x-csrf-token": token },
        body: JSON.stringify({ hand_over: answer, body: reason }),
      });
      return parseHandOver(response);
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

function repositoryQuery(repository: string | null): string {
  return repository === null ? "" : `?repository=${encodeURIComponent(repository)}`;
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

function handOverNotSent(error: string): HandOverResult {
  return { answered: false, error };
}

// What the API says of an answer to a hand-over, whatever the status: a body that is not its own is "not sent".
async function parseHandOver(response: Response): Promise<HandOverResult> {
  const unreadable = handOverNotSent("The answer could not be sent, and nothing was changed.");
  let body: Fields;
  try {
    body = fields(await response.json());
  } catch {
    return unreadable;
  }
  if (response.ok) return body["answered"] === true ? { answered: true, error: null } : unreadable;
  return handOverNotSent(errorOf(body) ?? unreadable.error!);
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
      trigger: verdictTrigger.read(row["trigger"]),
      changes:
        row["changes"] === null || row["changes"] === undefined
          ? null
          : list(row["changes"]).map((raw) => {
              const change = fields(raw);
              return { text: text(change["text"]), change: oneOf(change["change"], requirementChanges) };
            }),
      owed: parseOwed(verdict["owed"]),
      couldNotCheck: Array.isArray(verdict["could_not_check"]) ? verdict["could_not_check"].filter((note): note is string => typeof note === "string" && note !== "") : [],
      writtenVerdict: typeof verdict["written_verdict"] === "string" ? verdict["written_verdict"] : null,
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
          writtenStatus: typeof requirement["written_status"] === "string" ? requirement["written_status"] : null,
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


const parseSession = session.read;
const parseTickets = (body: unknown) => list(fields(body)["tickets"]).map(ticketSummary.read);
const parseQueue = (body: unknown) => list(fields(body)["waiting"]).map(queueEntry.read);
const parseFindings = (body: unknown) => list(fields(body)["findings"]).map(finding.read);
const parseFleet = fleetReport.read;
const parseTrace = ticketTrace.read;
const parseAttemptDiff = attemptDiff.read;
const parseAlerts = (body: unknown) => list(fields(body)["alerts"]).map(alert.read);
const parseSlo = sloReport.read;
const parseLabelQueue = labelQueue.read;
const parseCalibration = calibration.read;
const parseSchedule = schedule.read;
const parseRun = runDetail.read;
const parseTicket = ticketDetail.read;
const parseQuestions = (body: unknown) => list(fields(body)["questions"]).map(question.read);
const parseAgentText = agentText.read;
const parseGates = (body: unknown) => list(fields(body)["gates"]).map(gate.read);
const parseReviewEffort = reviewEffort.read;
const parseDays = (body: unknown) => list(fields(body)["days"]).map(spendDay.read);
const parseOverview = spendOverview.read;
const parseMergedTickets = mergedTickets.read;
const parseOutcomes = outcomeReport.read;
const parseDeviceToken = deviceToken.read;
const parseDeviceTokens = (body: unknown) => list(fields(body)["tokens"]).map(deviceToken.read);
