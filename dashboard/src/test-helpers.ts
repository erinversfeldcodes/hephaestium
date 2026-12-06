// What the tests of the dashboard share: a run made at a time, a fetch that answers one thing, and a
// time the tests count from, so that none of them writes its own and the copies drift apart.
import { vi, type Mock } from "vitest";
import type { Run } from "./api";
import { noSpend, unknownProvenance } from "./fixtures";

/** The time every test of a ticket counts its minutes from. */
export const T0 = Date.parse("2026-11-19T09:00:00Z");

/** The time `minutes` after `T0`, as the API writes a time. */
export const at = (minutes: number): string => new Date(T0 + minutes * 60_000).toISOString();

/** The time `minutes` after `T0`, in milliseconds: what a page is told is now. */
export const minutesAfter = (minutes: number): number => T0 + minutes * 60_000;

/** A run of the ticket that began `from` minutes after `T0` and ended `to` minutes after it, or is still going when `to` is null. */
export function run(id: string, kind: string, state: string, from: number, to: number | null, over: Partial<Run> = {}): Run {
  return {
    id,
    kind,
    state,
    approvedBy: "octocat",
    createdAt: at(from),
    startedAt: at(from),
    finishedAt: to === null ? null : at(to),
    trigger: null,
    pushed: null,
    branch: null,
    failedGate: null,
    worker: null,
    did: null,
    spend: noSpend,
    provenance: unknownProvenance,
    ...over,
  };
}

/** A fetch that answers every request with this status and this body as JSON, and records what it was asked. */
export function respond(status: number, body: unknown): Mock<typeof fetch> {
  return vi.fn<typeof fetch>(async () => new Response(JSON.stringify(body), { status }));
}
