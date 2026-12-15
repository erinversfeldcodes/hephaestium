import type { TicketTrace, TraceSpan } from "./api";

const words: Readonly<Record<string, string>> = {
  human_input: "A person is needed",
  timed_out: "A run ran out of time",
  gate_failed: "A gate failed",
  base_moved: "The base branch moved",
  runtime_failure: "The agent or the executor failed",
  review_blocked: "A review blocked the change",
  checks_failed: "The checks failed",
  none: "Nothing went wrong",
  unknown: "Not known",
};

/** A diagnosis's category, as a person says it. */
export function categoryWords(category: string): string {
  return words[category] ?? "Not known";
}

function attribute(span: TraceSpan, key: string): string | number | null {
  const value = span.attributes[key];
  return typeof value === "string" || typeof value === "number" ? value : null;
}

function names(span: TraceSpan, key: string): string {
  const value = span.attributes[key];
  return Array.isArray(value) ? value.join(", ") : "";
}

/** What started a run, from what the control plane recorded when it made it. A run made before that was recorded says so. */
export function causeWords(span: TraceSpan): string {
  const kind = attribute(span, "heph.cause.kind");
  switch (kind) {
    case "approved":
      return `approved by ${attribute(span, "heph.cause.approved_by") ?? "a person"}`;
    case "review_blocked": {
      const findings = Number(attribute(span, "heph.cause.findings") ?? 0);
      const lens = attribute(span, "heph.cause.lens");
      return `${findings} blocking ${findings === 1 ? "finding" : "findings"} from the ${lens ?? "a"} lens`;
    }
    case "gate_failed":
      return `the gate ${attribute(span, "heph.cause.gate") ?? "a gate"} failed`;
    case "checks_failed":
      return `the checks failed: ${names(span, "heph.cause.checks")}`;
    case "base_moved":
      return "the base branch moved";
    case "change_ready":
      return "the change of the run before it was ready to read";
    case "merged":
      return `pull request ${attribute(span, "heph.cause.pull_request") ?? "a pull request"} merged`;
    case "scheduled":
      return "the daily look at what is owed";
    case "reapproved":
      return "a person approved the ticket again";
    case "landed_elsewhere":
      return "another change landed what the ticket's pull request would have";
    case "questioning":
      return "the ticket was questioned for what it is missing";
    default:
      return "not recorded when it was made";
  }
}

function flat(span: TraceSpan): readonly TraceSpan[] {
  return [span, ...span.children.flatMap(flat)];
}

/** The runs of a trace, in the order they started. */
export function runsOf(trace: Pick<TicketTrace, "root">): readonly TraceSpan[] {
  return flat(trace.root)
    .filter((span) => span.kind === "run")
    .sort((a, b) => Date.parse(a.start) - Date.parse(b.start) || a.id.localeCompare(b.id));
}

/** The workload a run span stands for. */
export function workloadOf(span: TraceSpan): string {
  const id = span.attributes["heph.workload.id"];
  return typeof id === "string" ? id : span.id;
}
