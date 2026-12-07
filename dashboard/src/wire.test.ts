import { createClient } from "./api";
import { runDetail, days, fleet, fleetThin, deviceTokens, gates, outcomes, overview, mergedTickets, reviewEffort, slo, alerts, trace, attemptDiff, verdicts } from "./fixtures";
import {
  wireDays,
  wireFindings,
  wireFleet,
  wireGates,
  wireOutcomes,
  wireOverview,
  wireMergedTickets,
  wireQueue,
  wireQuestions,
  wireReviewEffort,
  wireRun,
  wireSchedule,
  wireSlo,
  wireAlerts,
  wireTrace,
  wireAttemptDiff,
  wireTicket,
  wireTickets,
  wireTokens,
  wireVerdicts,
  world,
  closedPullRequest,
  judgedVerdicts,
  failedRunDetail,
} from "../browser/wire";

// The browser tests answer the API from the fixtures through these. A check that the real client
// reads them back as the fixtures is what shows the browser tests are shown the fixtures.
function answering(path: string, body: unknown): typeof fetch {
  return async (input) => {
    if (String(input) !== path) return new Response(null, { status: 404 });
    return new Response(JSON.stringify(body), { status: 200 });
  };
}

describe("the browser tests' answers", () => {
  it("are read back by the client as the fixtures they were written from", async () => {
    const repository = "erinversfeldcodes/gazebolang";
    const read = (path: string, body: unknown) => createClient(answering(path, body));

    expect(await read("/api/tickets?limit=200", wireTickets(world.tickets)).tickets()).toEqual(world.tickets);
    expect(await read("/api/tickets/" + repository + "/12", wireTicket(world.detail)).ticket(repository, 12)).toEqual(world.detail);
    expect(await read("/api/workloads/w-2", wireRun(runDetail)).workload("w-2")).toEqual(runDetail);
    expect(await read("/api/workloads/w-9", wireRun(failedRunDetail)).workload("w-9")).toEqual(failedRunDetail);
    expect(await read("/api/queue", wireQueue(world.queue)).queue()).toEqual(world.queue);
    expect(await read(`/api/tickets/${repository}/12/findings`, wireFindings(world.findings)).findings(repository, 12)).toEqual(world.findings);
    expect(await read("/api/schedule", wireSchedule(world.schedule)).schedule()).toEqual(world.schedule);
    expect(await read("/api/slo", wireSlo(slo)).slo(null)).toEqual(slo);
    expect(await read("/api/alerts", wireAlerts(alerts)).alerts()).toEqual(alerts);
    expect(await read(`/api/tickets/${repository}/12/trace`, wireTrace(trace)).trace(repository, 12)).toEqual(trace);
    expect(await read(`/api/tickets/${repository}/12/attempts/diff?a=w-1&b=w-2`, wireAttemptDiff(attemptDiff)).attemptDiff(repository, 12, "w-1", "w-2")).toEqual(attemptDiff);
    expect(await read("/api/fleet", wireFleet(fleet)).fleet(null)).toEqual(fleet);
    expect(await read("/api/fleet?slots=5", wireFleet(fleetThin)).fleet(5)).toEqual(fleetThin);
    expect(await read("/api/questions", wireQuestions(world.questions)).questions()).toEqual(world.questions);
    expect(await read("/api/workloads/w-2/gates", wireGates(gates)).gates("w-2")).toEqual(gates);
    expect(await read(`/api/tickets/${repository}/12/verdicts`, wireVerdicts(verdicts)).verdicts(repository, 12)).toEqual(verdicts);
    expect(await read(`/api/tickets/${repository}/19/verdicts`, wireVerdicts(judgedVerdicts)).verdicts(repository, 19)).toEqual(judgedVerdicts);
    expect(judgedVerdicts.at(-1)!.owed.length).toBeGreaterThan(0);
    expect(await read(`/api/tickets/${repository}/12/review-effort`, wireReviewEffort(reviewEffort)).reviewEffort(repository, 12)).toEqual(reviewEffort);
    expect(await read(`/api/spend/days?repository=${encodeURIComponent(repository)}&days=14`, wireDays(days)).spendDays(repository, 14)).toEqual(days);
    expect(await read("/api/spend/overview?days=28", wireOverview(overview)).spendOverview(28)).toEqual(overview);
    expect(await read("/api/spend/merged?days=14", wireMergedTickets(mergedTickets)).mergedTickets(14)).toEqual(mergedTickets);
    expect(await read("/api/outcomes?group=skill&days=28", wireOutcomes(outcomes)).outcomes("skill", 28, { changeSize: null, ticketSize: null })).toEqual(outcomes);
    expect(await read("/api/device-tokens", wireTokens(deviceTokens)).deviceTokens()).toEqual(deviceTokens);
  });

  it("show a finding someone marked wrong, a verdict that waits on a person, and a closed pull request, as the fixtures hold them", () => {
    expect(world.findings.some((f) => f.wrong !== null)).toBe(true);
    expect(world.findings.map((f) => f.outcome)).toEqual(expect.arrayContaining(["fixed", "rejected", null]));
    expect(world.tickets.some((t) => t.needs?.kind === "verdict")).toBe(true);
    expect(closedPullRequest.state).toBe("closed");
  });
});
