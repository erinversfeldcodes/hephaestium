import { describe, expect, it, vi } from "vitest";
import { ApiError, createClient, webUrl } from "./api";
import { respond } from "./test-helpers";

describe("the API client, reading a run", () => {
  const body = { id: "w-9", repository: "o/r", ticket_number: 3, kind: "implementation", state: "failed", started_at: null, finished_at: null, did: null };

  it("reads the sittings a person had in a run, none where it sends none, and nothing it does not name", async () => {
    const sitting = {
      os_user: "erin",
      github_login: null,
      started_at: "2026-12-02T10:00:00Z",
      ended_at: "2026-12-02T10:07:30Z",
      seconds: 450,
      exit_code: null,
      turns_by: "person",
      process: 4242,
      transcript: "what a person typed",
    };
    const run = await createClient(respond(200, { ...body, interactive_sessions: [sitting] })).workload("w-9");
    expect(run?.interactiveSessions).toEqual([
      { osUser: "erin", githubLogin: null, startedAt: "2026-12-02T10:00:00Z", endedAt: "2026-12-02T10:07:30Z", seconds: 450, exitCode: null, turnsBy: "person", process: 4242 },
    ]);
    expect(JSON.stringify(run)).not.toContain("typed");

    expect((await createClient(respond(200, body)).workload("w-9"))?.interactiveSessions).toEqual([]);
    await expect(
      createClient(respond(200, { ...body, interactive_sessions: [{ ...sitting, seconds: "450" }] })).workload("w-9"),
    ).rejects.toBeInstanceOf(ApiError);
  });

  it("reads what a run reached and how many subagents it started, and null where that was not recorded", async () => {
    const reached = [
      { kind: "search", target: "tokio spawn_blocking docs" },
      { kind: "fetch", target: "https://docs.rs/tokio/" },
    ];
    const run = await createClient(respond(200, { ...body, subagents_started: 2, reached })).workload("w-9");
    expect(run?.subagentsStarted).toBe(2);
    expect(run?.reached).toEqual(reached);

    const none = await createClient(respond(200, { ...body, subagents_started: 0, reached: [] })).workload("w-9");
    expect(none?.subagentsStarted).toBe(0);
    expect(none?.reached).toEqual([]);

    for (const unknown of [{ subagents_started: null, reached: null }, {}]) {
      const old = await createClient(respond(200, { ...body, ...unknown })).workload("w-9");
      expect(old?.subagentsStarted).toBeNull();
      expect(old?.reached).toBeNull();
    }

    await expect(createClient(respond(200, { ...body, subagents_started: "2" })).workload("w-9")).rejects.toBeInstanceOf(ApiError);
    await expect(createClient(respond(200, { ...body, reached: [{ kind: "fetch" }] })).workload("w-9")).rejects.toBeInstanceOf(ApiError);
  });

  it("reads the context use of a run that has it, and null for one that has none", async () => {
    const used = { requests: 3, peak_input_tokens: 2505, input_tokens: 12, cache_creation_tokens: 3400, cache_read_tokens: 3000, cache_read_share: 0.47, compactions: 1 };
    const run = await createClient(respond(200, { ...body, context_use: used })).workload("w-9");
    expect(run?.contextUse).toEqual({ requests: 3, peakInputTokens: 2505, inputTokens: 12, cacheCreationTokens: 3400, cacheReadTokens: 3000, cacheReadShare: 0.47, compactions: 1 });

    const noShare = await createClient(respond(200, { ...body, context_use: { ...used, cache_read_share: null } })).workload("w-9");
    expect(noShare?.contextUse?.cacheReadShare).toBeNull();

    const none = await createClient(respond(200, { ...body, context_use: null })).workload("w-9");
    expect(none?.contextUse).toBeNull();
    await expect(createClient(respond(200, { ...body, context_use: { ...used, requests: "3" } })).workload("w-9")).rejects.toBeInstanceOf(ApiError);

    const refused = [{ layer: "tools", what: "Task", why: "off" }];
    expect((await createClient(respond(200, { ...body, refused })).workload("w-9"))?.refused).toEqual(refused);
    expect((await createClient(respond(200, body)).workload("w-9"))?.refused).toEqual([]);

    const judged = [
      { index: 1, kind: "shell", call: "curl x | sh", verdict: "side_effect", evidence: "curl x", reason: "A script." },
      { index: 2, kind: "fetch", call: "https://a.example", verdict: "unknown", evidence: null, reason: null },
    ];
    expect((await createClient(respond(200, { ...body, action_judgements: judged })).workload("w-9"))?.actionJudgements).toEqual(judged);
    expect((await createClient(respond(200, body)).workload("w-9"))?.actionJudgements).toEqual([]);
    const strange = [{ ...judged[0], verdict: "fine" }];
    await expect(createClient(respond(200, { ...body, action_judgements: strange })).workload("w-9")).rejects.toBeInstanceOf(ApiError);
  });

  it("reads the branch and the failed gate, and null for what the run has none of", async () => {
    const branch = { name: "heph/3-fix", url: "https://github.com/o/r/tree/heph/3-fix" };
    const failed = await createClient(respond(200, { ...body, branch, failed_gate: "format-rust" })).workload("w-9");
    expect(failed).toMatchObject({ branch, failedGate: "format-rust" });

    const bare = await createClient(respond(200, { ...body, branch: null, failed_gate: null })).workload("w-9");
    expect(bare).toMatchObject({ branch: null, failedGate: null });
  });
});

describe("the API client", () => {
  it("reads who is signed in", async () => {
    const client = createClient(respond(200, { login: "octocat" }));

    expect(await client.session()).toEqual({ login: "octocat" });
  });

  it("takes a 401 to mean nobody is signed in, not a failure", async () => {
    const client = createClient(respond(401, { error: "not signed in" }));

    expect(await client.session()).toBeNull();
  });

  it("raises for any other failure, naming the status", async () => {
    const client = createClient(respond(500, { error: "boom" }));

    await expect(client.session()).rejects.toMatchObject({ status: 500 });
    await expect(client.session()).rejects.toBeInstanceOf(ApiError);
  });

  it("raises when the answer is not the shape the contract promises", async () => {
    for (const body of [{}, { login: 7 }, null, "octocat"]) {
      const client = createClient(respond(200, body));

      await expect(client.session()).rejects.toBeInstanceOf(ApiError);
    }
  });

  it("passes on a network failure", async () => {
    const client = createClient(vi.fn(async () => Promise.reject(new TypeError("offline"))));

    await expect(client.session()).rejects.toThrow("offline");
  });

  it("only ever reads: every request is a GET that sends the session cookie and nothing else", async () => {
    const fetcher = respond(200, { login: "octocat" });

    await createClient(fetcher).session();

    const calls = vi.mocked(fetcher).mock.calls;
    expect(calls).toHaveLength(1);
    const [url, init] = calls[0] ?? [];
    expect(url).toBe("/api/session");
    expect(init?.method ?? "GET").toBe("GET");
    expect(init?.body).toBeUndefined();
    expect(init?.credentials).toBe("same-origin");
  });

  describe("a question", () => {
    const row = {
      workload: "w-3",
      repository: "o/r",
      ticket: 12,
      title: "T",
      question: "Which database?",
      asked_at: "2026-11-20T11:00:00Z",
      earlier_answer: "Use Postgres.",
      about: "Guards survive a restart",
      recommended: "Postgres, because the rest of the state is there.",
    };

    it("is the one waiting for this ticket, read from the list of questions", async () => {
      const fetcher = respond(200, { questions: [{ ...row, ticket: 7 }, row] });

      expect(await createClient(fetcher).question("o/r", 12)).toEqual({
        workload: "w-3",
        repository: "o/r",
        ticket: 12,
        title: "T",
        question: "Which database?",
        askedAt: "2026-11-20T11:00:00Z",
        earlierAnswer: "Use Postgres.",
        about: "Guards survive a restart",
        recommended: "Postgres, because the rest of the state is there.",
      });
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/questions");
    });

    it("has no requirement it is about and no recommended answer when the API says neither", async () => {
      const { about: _about, recommended: _recommended, ...bare } = row;
      const [read] = await createClient(respond(200, { questions: [{ ...bare, about: null, recommended: null }] })).questions();
      expect(read).toMatchObject({ about: null, recommended: null });
      const [absent] = await createClient(respond(200, { questions: [bare] })).questions();
      expect(absent).toMatchObject({ about: null, recommended: null });
    });

    it("is null when none waits for the ticket, and not mixed up with another repository's", async () => {
      const fetcher = respond(200, { questions: [{ ...row, repository: "o/other" }] });

      expect(await createClient(fetcher).question("o/r", 12)).toBeNull();
    });

    it("lists every waiting question, with GET only", async () => {
      const fetcher = respond(200, { questions: [row, { ...row, ticket: 7 }] });

      const all = await createClient(fetcher).questions();

      expect(all.map((q) => q.ticket)).toEqual([12, 7]);
      expect(vi.mocked(fetcher).mock.calls[0]?.[1]?.method).toBe("GET");
    });

    it("raises on a row that is not the shape promised", async () => {
      await expect(
        createClient(respond(200, { questions: [{ ...row, question: 3 }] })).question("o/r", 12),
      ).rejects.toBeInstanceOf(ApiError);
    });
  });

  describe("a reply", () => {
    function exchange(post: Response): typeof fetch {
      return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) =>
        String(input) === "/api/csrf" && (init?.method ?? "GET") === "GET"
          ? new Response(JSON.stringify({ csrfToken: "the-csrf-token" }), { status: 200 })
          : post,
      );
    }

    it("asks for a CSRF token and then posts the reply with it, to the ticket's own address and nowhere else", async () => {
      const fetcher = exchange(new Response(JSON.stringify({ commented: true, approved: true }), { status: 200 }));

      const result = await createClient(fetcher).reply("o/r", 12, "Use Postgres.");

      expect(result).toEqual({ commented: true, approved: true, error: null });
      const calls = vi.mocked(fetcher).mock.calls;
      expect(calls.map(([url, init]) => `${init?.method ?? "GET"} ${String(url)}`)).toEqual([
        "GET /api/csrf",
        "POST /api/tickets/o/r/12/reply",
      ]);
      const [, init] = calls[1] ?? [];
      expect(init?.credentials).toBe("same-origin");
      expect(new Headers(init?.headers).get("x-csrf-token")).toBe("the-csrf-token");
      expect(new Headers(init?.headers).get("content-type")).toBe("application/json");
      expect(JSON.parse(String(init?.body))).toEqual({ body: "Use Postgres." });
    });

    it("says what was done when the API refuses part of it, in the API's own words", async () => {
      const refused = new Response(
        JSON.stringify({ error: "GitHub refused the approval", commented: true, approved: false }),
        { status: 403 },
      );

      expect(await createClient(exchange(refused)).reply("o/r", 12, "x")).toEqual({
        commented: true,
        approved: false,
        error: "GitHub refused the approval",
      });
    });

    it("says nothing was sent when the answer is not one it understands", async () => {
      const result = await createClient(exchange(new Response("<html>", { status: 502 }))).reply("o/r", 12, "x");

      expect(result).toEqual({
        commented: false,
        approved: false,
        error: "The reply could not be sent, and nothing was changed.",
      });
    });

    it("sends nothing when no CSRF token could be had", async () => {
      const fetcher = vi.fn(async () => new Response("{}", { status: 401 }));

      const result = await createClient(fetcher).reply("o/r", 12, "x");

      expect(result).toMatchObject({ commented: false, approved: false });
      expect(result.error).toContain("sign in");
      expect(vi.mocked(fetcher)).toHaveBeenCalledTimes(1);
    });

    it("makes no other write: every call but that one POST is a GET", async () => {
      const fetcher = exchange(new Response(JSON.stringify({ commented: true, approved: true }), { status: 200 }));
      const client = createClient(fetcher);

      await client.reply("o/r", 12, "x");
      await client.question("o/r", 12).catch(() => null);
      await client.tickets().catch(() => null);

      const methods = vi.mocked(fetcher).mock.calls.map(([, init]) => init?.method ?? "GET");
      expect(methods.filter((method) => method !== "GET")).toEqual(["POST"]);
    });
  });

  describe("an answer to what a pull request was handed over for", () => {
    function exchange(post: Response): typeof fetch {
      return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) =>
        String(input) === "/api/csrf" && (init?.method ?? "GET") === "GET"
          ? new Response(JSON.stringify({ csrfToken: "the-csrf-token" }), { status: 200 })
          : post,
      );
    }

    it("posts the answer and the reason with the CSRF token to the ticket's reply address, as an answer to a question is", async () => {
      const fetcher = exchange(new Response(JSON.stringify({ answered: true }), { status: 200 }));

      const result = await createClient(fetcher).answerHandOver("o/r", 12, "wrong", "The job is small.");

      expect(result).toEqual({ answered: true, error: null });
      const calls = vi.mocked(fetcher).mock.calls;
      expect(calls.map(([url, init]) => `${init?.method ?? "GET"} ${String(url)}`)).toEqual(["GET /api/csrf", "POST /api/tickets/o/r/12/reply"]);
      const [, init] = calls[1] ?? [];
      expect(init?.credentials).toBe("same-origin");
      expect(new Headers(init?.headers).get("x-csrf-token")).toBe("the-csrf-token");
      expect(JSON.parse(String(init?.body))).toEqual({ hand_over: "wrong", body: "The job is small." });
    });

    it("says what the API said when it refuses, and that nothing was changed when it says nothing it understands", async () => {
      const refused = new Response(JSON.stringify({ error: "nothing was handed over on this ticket" }), { status: 409 });
      expect(await createClient(exchange(refused)).answerHandOver("o/r", 12, "confirm", "")).toEqual({
        answered: false,
        error: "nothing was handed over on this ticket",
      });
      expect(await createClient(exchange(new Response("<html>", { status: 502 }))).answerHandOver("o/r", 12, "confirm", "")).toEqual({
        answered: false,
        error: "The answer could not be sent, and nothing was changed.",
      });
    });

    it("sends nothing when no CSRF token could be had", async () => {
      const fetcher = vi.fn(async () => new Response("{}", { status: 401 }));
      const result = await createClient(fetcher).answerHandOver("o/r", 12, "confirm", "");
      expect(result.answered).toBe(false);
      expect(result.error).toContain("sign in");
      expect(vi.mocked(fetcher)).toHaveBeenCalledTimes(1);
    });
  });

  describe("tickets", () => {
    const row = {
      repository: "o/r",
      number: 3,
      title: "A title",
      workloads: 2,
      settled_at: "2026-11-20T11:00:00Z",
      latest: { id: "w", state: "succeeded", kind: "revision", at: "2026-11-20T10:00:00Z" },
      runs: [],
      spend_usd: 0,
      needs: null,
    };

    it("reads a waiting ticket that has no run, with its wait", async () => {
      const waiting = { since: "2026-11-23T10:00:00Z", approved_by: "maint", no_worker: true };
      const tickets = await createClient(
        respond(200, { tickets: [{ ...row, latest: null, workloads: 0, settled_at: null, waiting }] }),
      ).tickets();

      expect(tickets[0]).toMatchObject({
        latest: null,
        waiting: { since: "2026-11-23T10:00:00Z", approvedBy: "maint", noWorker: true },
      });
    });

    it("reads the list, in camel case, and asks only for the list", async () => {
      const fetcher = respond(200, { tickets: [row, { ...row, number: 4, title: null, settled_at: null }] });

      const tickets = await createClient(fetcher).tickets();

      expect(tickets).toHaveLength(2);
      expect(tickets[0]).toEqual({
        repository: "o/r",
        number: 3,
        title: "A title",
        workloads: 2,
        settledAt: "2026-11-20T11:00:00Z",
        latest: { id: "w", state: "succeeded", kind: "revision", at: "2026-11-20T10:00:00Z" },
        waiting: null,
        pullRequest: null,
        runs: [],
        spendUsd: 0,
        needs: null,
        held: null,
        stalled: null,
        approvedAt: null,
        mergedAt: null,
      });
      expect(tickets[1]).toMatchObject({ title: null, settledAt: null });
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/tickets?limit=200");
    });

    it("raises on a row that is not the shape promised", async () => {
      await expect(createClient(respond(200, { tickets: [{ ...row, number: "3" }] })).tickets()).rejects.toBeInstanceOf(ApiError);
      await expect(createClient(respond(200, { tickets: "none" })).tickets()).rejects.toBeInstanceOf(ApiError);
    });

    it("raises on 401 so the page can offer the sign-in", async () => {
      await expect(createClient(respond(401, {})).tickets()).rejects.toMatchObject({ status: 401 });
    });
  });

  describe("a ticket", () => {
    const body = {
      repository: "o/r",
      number: 3,
      title: "A title",
      url: "https://github.com/o/r/issues/3",
      workloads: [
        {
          id: "w",
          repository: "o/r",
          ticket_number: 3,
          kind: "implementation",
          state: "blocked",
          reason: "something an agent said",
          parent_id: null,
          approved_by: "octocat",
          started_at: "2026-11-20T10:00:00Z",
          finished_at: null,
          settled_at: null,
          created_at: "2026-11-20T09:00:00Z",
          spend: { usd: 0, tokens: 0, tokens_by_kind: { input: 0, output: 0, cache_creation: 0, cache_read: 0 }, running: false },
          provenance: { control_plane: { known: false }, executor: { known: false } },
        },
      ],
      approved_at: "2026-11-20T08:59:00Z",
      merged_at: null,
      paths: [],
      held: null,
      spend: { totals: { usd: 2 }, by_kind: { implementation: { usd: 2 } }, workloads: 1, parts: null },
    };

    it("reads the ticket, its runs and its spend, and leaves the run's reason unread", async () => {
      const fetcher = respond(200, body);

      const ticket = await createClient(fetcher).ticket("o/r", 3);

      expect(ticket).toEqual({
        repository: "o/r",
        number: 3,
        title: "A title",
        url: "https://github.com/o/r/issues/3",
        pullRequest: null,
        approvedAt: "2026-11-20T08:59:00Z",
        mergedAt: null,
        workloads: [
          {
            id: "w",
            kind: "implementation",
            state: "blocked",
            approvedBy: "octocat",
            createdAt: "2026-11-20T09:00:00Z",
            startedAt: "2026-11-20T10:00:00Z",
            finishedAt: null,
            trigger: null,
            pushed: null,
            branch: null,
            failedGate: null,
            worker: null,
            did: null,
            spend: { usd: 0, tokens: 0, tokensByKind: { input: 0, output: 0, cacheCreation: 0, cacheRead: 0 }, running: false },
            provenance: { controlPlane: { known: false }, executor: { known: false } },
          },
        ],
        needs: null,
        paths: [],
        held: null,
        stalled: null,
        followUps: [],
        spend: { totals: { usd: 2 }, byKind: { implementation: { usd: 2 } }, workloads: 1 },
      });
      expect(JSON.stringify(ticket)).not.toContain("something an agent said");
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/tickets/o/r/3");
    });

    it("reads what the ticket needs of a person, why a run failed, and the branch a run pushed", async () => {
      const failed = { ...body.workloads[0], state: "failed", failed_gate: "format-rust", branch: { name: "heph/3-fix", url: "https://github.com/o/r/tree/heph/3-fix" } };
      const ticket = await createClient(
        respond(200, { ...body, workloads: [failed], needs: { kind: "failure", step: "format-rust", runs: 3, reason: "the format-rust gate failed" } }),
      ).ticket("o/r", 3);

      expect(ticket?.needs).toEqual({ kind: "failure", step: "format-rust", runs: 3, reason: "the format-rust gate failed" });
      expect(ticket?.workloads[0]?.failedGate).toBe("format-rust");
      expect(ticket?.workloads[0]?.branch).toEqual({ name: "heph/3-fix", url: "https://github.com/o/r/tree/heph/3-fix" });
    });

    it("reads each kind of need from a ticket as the board's row does, and a failure with no reason", async () => {
      const needs = async (value: unknown) => (await createClient(respond(200, { ...body, needs: value })).ticket("o/r", 3))?.needs;
      expect(await needs({ kind: "question", text: "Which?" })).toEqual({ kind: "question", text: "Which?" });
      expect(await needs({ kind: "cancelled" })).toEqual({ kind: "cancelled" });
      expect(await needs({ kind: "verdict", verdict: "owed", holding: ["a day of soak"] })).toEqual({ kind: "verdict", verdict: "owed", holding: ["a day of soak"] });
      expect(await needs({ kind: "failure", step: "build", runs: 1, reason: null })).toEqual({ kind: "failure", step: "build", runs: 1, reason: null });
      expect(await needs(null)).toBeNull();
      await expect(needs({ kind: "rain" })).rejects.toBeInstanceOf(ApiError);
      expect(await needs({ kind: "hand_over", text: "It was not revised.", checks: ["preview"], answer: null })).toEqual({
        kind: "hand_over",
        text: "It was not revised.",
        checks: ["preview"],
        answer: null,
      });
      const given = { answer: "wrong", reason: "It is small.", by: "octocat", at: "2026-12-12T09:00:00Z" };
      expect(await needs({ kind: "hand_over", text: "t", checks: ["preview"], answer: given })).toEqual({ kind: "hand_over", text: "t", checks: ["preview"], answer: given });
      await expect(needs({ kind: "hand_over", text: "t", checks: ["preview"], answer: { ...given, answer: "maybe" } })).rejects.toBeInstanceOf(ApiError);
    });

    it("reads the sentence saying what each run did, or nothing for a run that has not finished", async () => {
      const ticket = await createClient(
        respond(200, { ...body, workloads: [{ ...body.workloads[0], did: "Opened pull request #4." }, { ...body.workloads[0], id: "x", did: null }] }),
      ).ticket("o/r", 3);
      expect(ticket?.workloads.map((w) => w.did)).toEqual(["Opened pull request #4.", null]);
    });

    it("is null when the API has no such ticket", async () => {
      expect(await createClient(respond(404, { error: "not found" })).ticket("o/r", 3)).toBeNull();
    });

    it("raises on another failure or a shape not promised", async () => {
      await expect(createClient(respond(500, {})).ticket("o/r", 3)).rejects.toMatchObject({ status: 500 });
      await expect(createClient(respond(200, { ...body, workloads: [{}] })).ticket("o/r", 3)).rejects.toBeInstanceOf(ApiError);
    });
  });

  describe("what an agent said in a run", () => {
    it("reads the account and the question from the run's own route", async () => {
      const fetcher = respond(200, { workload: "w-1", account: "It is in a.ex.", question: "Which one?" });
      const client = createClient(fetcher);

      expect(await client.agentText("w-1")).toEqual({
        account: "It is in a.ex.",
        question: "Which one?",
        diagnosis: null,
        findings: [],
      });
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/workloads/w-1/account");
    });

    it("has neither when the run said nothing and asked nothing", async () => {
      const client = createClient(respond(200, { workload: "w-1", account: null, question: null }));

      expect(await client.agentText("w-1")).toEqual({ account: null, question: null, diagnosis: null, findings: [] });
    });

    it("reads the diagnosis and what is said of each finding", async () => {
      const finding = { finding: "spec review: Item 4", changed: "added it", evidence: "test x", cannot: "" };
      const body = { workload: "w-1", account: null, question: null, diagnosis: "The suite never finished.", findings: [finding] };

      const text = await createClient(respond(200, body)).agentText("w-1");

      expect(text.diagnosis).toBe("The suite never finished.");
      expect(text.findings).toEqual([finding]);
    });

    it("raises on 401 and on a shape not promised", async () => {
      await expect(createClient(respond(401, {})).agentText("w-1")).rejects.toMatchObject({ status: 401 });
      await expect(createClient(respond(200, { account: 7 })).agentText("w-1")).rejects.toBeInstanceOf(ApiError);
    });
  });

  describe("spend by day", () => {
    it("reads the days for a repository, with the repository and the days in the request", async () => {
      const fetcher = respond(200, { days: [{ day: "2026-11-20", totals: { usd: 1, tokens: 5 } }] });

      expect(await createClient(fetcher).spendDays("o/r", 14)).toEqual([
        { day: "2026-11-20", totals: { usd: 1, tokens: 5 } },
      ]);
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/spend/days?repository=o%2Fr&days=14");
    });

    it("raises on a total that is not a number", async () => {
      const fetcher = respond(200, { days: [{ day: "2026-11-20", totals: { usd: "1" } }] });

      await expect(createClient(fetcher).spendDays("o/r", 14)).rejects.toBeInstanceOf(ApiError);
    });
  });

  describe("the spend overview", () => {
    const wire = {
      days: [
        {
          day: "2026-11-20",
          totals: { usd: 2.5, tokens: 9 },
          by_repository: { "o/r": { usd: 0.5 }, "o/s": { usd: 2 } },
          by_kind: { implementation: { usd: 2.4 }, review: { usd: 0.1 } },
          runs_finished: 2,
        },
      ],
      repositories: { "o/r": { usd: 0.5 }, "o/s": { usd: 2 } },
      by_kind: { implementation: { usd: 2.4 }, review: { usd: 0.1 } },
      totals: { usd: 2.5, tokens: 9 },
    };

    it("reads every repository's spend by day, repository and kind of step, with the runs that ended, in one request for the days asked", async () => {
      const fetcher = respond(200, wire);

      expect(await createClient(fetcher).spendOverview(28)).toEqual({
        days: [
          {
            day: "2026-11-20",
            totals: { usd: 2.5, tokens: 9 },
            byRepository: { "o/r": { usd: 0.5 }, "o/s": { usd: 2 } },
            byKind: { implementation: { usd: 2.4 }, review: { usd: 0.1 } },
            runsFinished: 2,
          },
        ],
        repositories: { "o/r": { usd: 0.5 }, "o/s": { usd: 2 } },
        byKind: { implementation: { usd: 2.4 }, review: { usd: 0.1 } },
        totals: { usd: 2.5, tokens: 9 },
      });
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/spend/overview?days=28");
      expect(vi.mocked(fetcher).mock.calls[0]?.[1]?.method).toBe("GET");
    });

    it("reads a window with no spend as nothing", async () => {
      expect(await createClient(respond(200, { days: [], repositories: {}, by_kind: {}, totals: {} })).spendOverview(28)).toEqual({
        days: [],
        repositories: {},
        byKind: {},
        totals: {},
      });
    });

    it("reads what the merged tickets spent from its own endpoint, in the shape the control plane serves", async () => {
      const served = { days: 14, merged: 3, known: 2, usd: { total: 3, mean: 1.5, median: 1.5 }, tickets: [{ repository: "o/r", number: 4, usd: 1 }] };
      const fetcher = respond(200, served);
      expect(await createClient(fetcher).mergedTickets(14)).toEqual({ days: 14, merged: 3, known: 2, usd: { total: 3, mean: 1.5, median: 1.5 } });
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/spend/merged?days=14");
    });

    it("reads a window in which no ticket's spend is known as no figures, and refuses a median that is not a number", async () => {
      const none = { days: 14, merged: 0, known: 0, usd: null, tickets: [] };
      expect(await createClient(respond(200, none)).mergedTickets(14)).toEqual({ days: 14, merged: 0, known: 0, usd: null });
      const bad = { ...none, merged: 1, known: 1, usd: { total: 1, mean: 1, median: "1.5" } };
      await expect(createClient(respond(200, bad)).mergedTickets(14)).rejects.toBeInstanceOf(ApiError);
    });

    it("raises on a total that is not a number, or a day with no count of the runs that ended", async () => {
      const bad = { ...wire, days: [{ ...wire.days[0], totals: { usd: "2" } }] };
      await expect(createClient(respond(200, bad)).spendOverview(28)).rejects.toBeInstanceOf(ApiError);
      const none = { ...wire, days: [{ ...wire.days[0], runs_finished: undefined }] };
      await expect(createClient(respond(200, none)).spendOverview(28)).rejects.toBeInstanceOf(ApiError);
    });
  });

  describe("a workload", () => {
    const body = {
      id: "w-2",
      repository: "o/r",
      ticket_number: 12,
      kind: "review",
      state: "running",
      reason: "the agent's own words, which are not read here",
      parent_id: null,
      approved_by: "octocat",
      started_at: "2026-11-20T10:00:05Z",
      finished_at: null,
      settled_at: null,
      created_at: "2026-11-20T10:00:00Z",
    };

    it("is read without its reason, so what an agent said cannot reach a page by this route", async () => {
      const fetcher = respond(200, body);

      const run = await createClient(fetcher).workload("w-2");

      expect(run).toEqual({
        id: "w-2",
        repository: "o/r",
        ticket: 12,
        kind: "review",
        state: "running",
        startedAt: "2026-11-20T10:00:05Z",
        finishedAt: null,
        did: null,
        branch: null,
        failedGate: null,
        // An answer that says nothing of the agent reads as nothing recorded.
        agent: { runtime: null, sessionId: null, container: null },
        interactiveSessions: [],
        contextUse: null,
        refused: [],
        actionJudgements: [],
        subagentsStarted: null,
        reached: null,
      });
      expect(JSON.stringify(run)).not.toContain("own words");
      expect((await createClient(respond(200, { ...body, did: "Cancelled." })).workload("w-2"))?.did).toBe("Cancelled.");
      expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/workloads/w-2");
      expect(vi.mocked(fetcher).mock.calls[0]?.[1]?.method).toBe("GET");
    });

    it("is null when there is none, and raises on a body that is not the shape promised", async () => {
      expect(await createClient(respond(404, {})).workload("nope")).toBeNull();
      await expect(createClient(respond(200, { ...body, state: 3 })).workload("w-2")).rejects.toBeInstanceOf(ApiError);
    });
  });
});

describe("reading what a ticket needs from the ticket list", () => {
  const respond = (body: unknown) => async () => new Response(JSON.stringify(body), { status: 200 });
  const row = { repository: "o/r", number: 3, title: "T", workloads: 3, settled_at: null, latest: null, waiting: null, pull_request: null };

  it("reads that a ticket needs a person because its run was cancelled", async () => {
    const tickets = await createClient(
      respond({ tickets: [{ ...row, needs: { kind: "cancelled" }, runs: [], spend_usd: 0 }] }),
    ).tickets();

    expect(tickets[0]?.needs).toEqual({ kind: "cancelled" });
  });

  it("reads a question, a failure, and nothing for a ticket that needs none", async () => {
    const tickets = await createClient(
      respond({
        tickets: [
          { ...row, needs: { kind: "question", text: "Which?" }, runs: [], spend_usd: 0 },
          { ...row, number: 4, needs: { kind: "failure", step: "format-rust", runs: 3, reason: "the format-rust gate failed" }, runs: [{ kind: "implementation", state: "failed", lens: null, at: "2026-11-20T10:00:00Z", failed_gate: "format-rust" }], spend_usd: 6.1 },
          { ...row, number: 5, needs: null, runs: [], spend_usd: 0 },
        ],
      }),
    ).tickets();

    expect(tickets[0]?.needs).toEqual({ kind: "question", text: "Which?" });
    expect(tickets[1]?.needs).toEqual({ kind: "failure", step: "format-rust", runs: 3, reason: "the format-rust gate failed" });
    expect(tickets[1]?.runs[0]?.failedGate).toBe("format-rust");
    expect(tickets[1]?.spendUsd).toBe(6.1);
    expect(tickets[2]?.needs).toBeNull();
  });

});

describe("the ticket's text each run was given", () => {
  // Read from the body as the control plane writes it, so that a field renamed on either side
  // is noticed here.
  it("is read from the run's ticket_sha256", async () => {
    const run = { id: "a", kind: "implementation", state: "completed", approved_by: "o", created_at: "2026-12-01T00:00:00Z", started_at: null, finished_at: null, spend: { usd: 0, tokens: 0, tokens_by_kind: { input: 0, output: 0, cache_creation: 0, cache_read: 0 }, running: false }, provenance: { control_plane: { known: false }, executor: { known: false } }, };
    const body = {
      repository: "o/r",
      number: 12,
      title: "T",
      url: null,
      pull_request: null,
      workloads: [{ ...run, ticket_sha256: "abc123" }, { ...run, id: "b" }],
      spend: { totals: {}, by_kind: {}, workloads: 0 },
    };

    const ticket = await createClient(respond(200, body)).ticket("o/r", 12);

    expect(ticket?.workloads.map((w) => w.ticketText)).toEqual(["abc123", undefined]);
  });
});

describe("what is open", () => {
  it("is read from its own route", async () => {
    const fetcher = respond(200, { open: 3, limit: 5, in_flight: 2, needs_you: 1 });

    expect(await createClient(fetcher).schedule()).toEqual({ open: 3, limit: 5, inFlight: 2, needsYou: 1 });
    expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/schedule");
  });
});

describe("the closed sets of words the API speaks", () => {
  const ticketRow = {
    repository: "o/r",
    number: 3,
    title: null,
    workloads: 1,
    settled_at: null,
    latest: null,
    runs: [],
    spend_usd: 0,
    needs: null,
  };
  const tickets = (over: Record<string, unknown>) => createClient(respond(200, { tickets: [{ ...ticketRow, ...over }] })).tickets();
  const finding = {
    workload: "w1",
    key: "k1",
    source: "review",
    lens: "rust",
    round: 1,
    title: "an unwrap",
    severity: "P1",
    location: null,
    evidence: null,
    revision: null,
    outcome: null,
    said_by: null,
    wrong: null,
  };
  const findings = (over: Record<string, unknown>) => createClient(respond(200, { findings: [{ ...finding, ...over }] })).findings("o/r", 3);

  it.each(["met", "owed", "not_met", "cannot_judge"])("reads the verdict %s of a judged ticket and of a run", async (verdict) => {
    const [row] = await tickets({
      needs: { kind: "verdict", verdict, holding: [] },
      runs: [{ kind: "completeness", state: "completed", lens: null, at: "2026-11-20T10:00:00Z", failed_gate: null, verdict }],
    });

    expect(row?.needs).toEqual({ kind: "verdict", verdict, holding: [] });
    expect(row?.runs[0]?.verdict).toBe(verdict);
  });

  it("raises on a verdict it does not know, in a need or on a run", async () => {
    await expect(tickets({ needs: { kind: "verdict", verdict: "maybe", holding: [] } })).rejects.toBeInstanceOf(ApiError);
    const run = { kind: "completeness", state: "completed", lens: null, at: "2026-11-20T10:00:00Z", failed_gate: null, verdict: "maybe" };
    await expect(tickets({ runs: [run] })).rejects.toBeInstanceOf(ApiError);
  });

  it("raises on a need of a kind it does not know", async () => {
    await expect(tickets({ needs: { kind: "rain" } })).rejects.toBeInstanceOf(ApiError);
  });

  it.each(["fixed", "rejected"])("reads the outcome %s of a finding", async (outcome) => {
    expect((await findings({ outcome }))[0]?.outcome).toBe(outcome);
  });

  it("raises on an outcome or a source of a finding it does not know", async () => {
    await expect(findings({ outcome: "ignored" })).rejects.toBeInstanceOf(ApiError);
    await expect(findings({ source: "a dream" })).rejects.toBeInstanceOf(ApiError);
  });

  it("raises on a kind of a waiting run it does not know", async () => {
    const waiting = { id: "a", repository: "o/r", ticket: 1, title: null, kind: "dance", lens: null, created_at: "x", due_at: null, pinned: false, waits_for: "x" };

    await expect(createClient(respond(200, { waiting: [waiting] })).queue()).rejects.toBeInstanceOf(ApiError);
  });
});

describe("what holds a ticket", () => {
  const row = {
    repository: "o/r",
    number: 3,
    title: null,
    workloads: 0,
    settled_at: null,
    latest: null,
    runs: [],
    spend_usd: 0,
    needs: null,
  };
  const read = (over: Record<string, unknown>) => createClient(respond(200, { tickets: [{ ...row, ...over }] })).tickets();

  it("is the reason the API gives, or null when it gives none or leaves it out", async () => {
    expect((await read({ held: "held at the limit: open 3/3" }))[0]?.held).toBe("held at the limit: open 3/3");
    expect((await read({ held: null }))[0]?.held).toBeNull();
    expect((await read({}))[0]?.held).toBeNull();
  });

  it("raises on a reason that is not text", async () => {
    await expect(read({ held: 3 })).rejects.toBeInstanceOf(ApiError);
  });
});

describe("what a stalled ticket waits for", () => {
  const row = { repository: "o/r", number: 3, title: null, workloads: 1, settled_at: null, latest: null, runs: [], spend_usd: 0, needs: null };
  const read = (over: Record<string, unknown>) => createClient(respond(200, { tickets: [{ ...row, ...over }] })).tickets();

  it("is read with its time, its kind and its words, and is null when the API gives none", async () => {
    const found = { since: "2026-12-14T09:00:00Z", waiting_for: "disk", text: "no worker is claiming: free disk is 4.1 GB, the floor is 5 GB" };
    expect((await read({ stalled: found }))[0]?.stalled).toEqual({ since: found.since, waitingFor: "disk", text: found.text });
    expect((await read({ stalled: null }))[0]?.stalled).toBeNull();
    expect((await read({}))[0]?.stalled).toBeNull();
  });

  it("raises on a kind it does not know", async () => {
    await expect(read({ stalled: { since: "2026-12-14T09:00:00Z", waiting_for: "nothing", text: "t" } })).rejects.toBeInstanceOf(ApiError);
  });
});

describe("what a worker says of its disk", () => {
  const token = { id: "t", name: "laptop", createdAt: "2026-12-01T00:00:00Z", lastSeenAt: null, revokedAt: null, connected: true, slots: 1, running: 0 };
  const read = (disk: unknown) => createClient(respond(200, { tokens: [{ ...token, disk }] })).deviceTokens();

  it("is read with its figures and its times, and is null when the worker has said nothing", async () => {
    const said = { refusing: true, freeBytes: 4_100_000_000, floorBytes: 5_000_000_000, reportedAt: "2026-12-14T09:00:00Z", refusingSince: "2026-12-14T09:00:00Z", clearedAt: null };
    expect((await read(said))[0]?.disk).toEqual(said);
    expect((await read(null))[0]?.disk).toBeNull();
  });
});

describe("a ticket's findings", () => {
  const body = {
    findings: [
      {
        workload: "w1",
        key: "k1",
        source: "before the push",
        lens: "rust",
        round: 1,
        title: "an unwrap",
        severity: "P1",
        location: "src/a.rs:4",
        evidence: "it shows",
        revision: "return the error",
        outcome: "fixed",
        said_by: "the next review",
        wrong: null,
      },
      {
        workload: "w2",
        key: "k2",
        source: "review",
        lens: "spec",
        round: 2,
        title: "a gap",
        severity: null,
        location: null,
        evidence: null,
        revision: null,
        outcome: "rejected",
        said_by: "the next review",
        wrong: { by: "octocat", at: "2026-12-01T10:00:00Z" },
      },
    ],
  };

  it("are read in camel case, with who called one wrong and when, and each outcome", async () => {
    const fetcher = respond(200, body);

    const found = await createClient(fetcher).findings("o/r", 3);

    expect(found).toEqual([
      {
        workload: "w1",
        key: "k1",
        source: "before the push",
        lens: "rust",
        round: 1,
        title: "an unwrap",
        severity: "P1",
        location: "src/a.rs:4",
        evidence: "it shows",
        revision: "return the error",
        outcome: "fixed",
        saidBy: "the next review",
        wrong: null,
      },
      {
        workload: "w2",
        key: "k2",
        source: "review",
        lens: "spec",
        round: 2,
        title: "a gap",
        severity: null,
        location: null,
        evidence: null,
        revision: null,
        outcome: "rejected",
        saidBy: "the next review",
        wrong: { by: "octocat", at: "2026-12-01T10:00:00Z" },
      },
    ]);
    expect(vi.mocked(fetcher).mock.calls[0]?.[0]).toBe("/api/tickets/o/r/3/findings");
  });

  it("raises on a mark that lacks who made it", async () => {
    const bad = { findings: [{ ...body.findings[1], wrong: { at: "2026-12-01T10:00:00Z" } }] };

    await expect(createClient(respond(200, bad)).findings("o/r", 3)).rejects.toBeInstanceOf(ApiError);
  });
});

describe("why a revision started, and what a run pushed", () => {
  const run = {
    id: "a",
    kind: "revision",
    state: "completed",
    approved_by: "o",
    created_at: "2026-12-01T00:00:00Z",
    started_at: null,
    finished_at: null,
    spend: { usd: 0.11, tokens: 250000, tokens_by_kind: { input: 1, output: 2, cache_creation: 3, cache_read: 4 }, running: true },
    provenance: { control_plane: { known: false }, executor: { known: false } },
  };
  const ticketWith = (workload: Record<string, unknown>) => ({
    repository: "o/r",
    number: 12,
    title: "T",
    url: null,
    pull_request: null,
    approved_at: "2026-12-01T00:00:00Z",
    merged_at: "2026-12-02T10:30:00.000000Z",
    paths: [],
    held: null,
    workloads: [{ ...run, ...workload }],
    spend: { totals: {}, by_kind: {}, workloads: 0 },
  });
  const read = async (workload: Record<string, unknown>) => (await createClient(respond(200, ticketWith(workload))).ticket("o/r", 12))!;

  it.each([
    [{ kind: "gate_failed", gate: "format-rust" }, { kind: "gate_failed", gate: "format-rust" }],
    [{ kind: "gate_failed", gate: "format-rust", checks: ["format-rust"] }, { kind: "gate_failed", gate: "format-rust" }],
    [{ kind: "review_blocked", lens: "spec", findings: 2 }, { kind: "review_blocked", lens: "spec", findings: 2 }],
    [{ kind: "checks_failed", checks: ["rust", "docs"] }, { kind: "checks_failed", checks: ["rust", "docs"] }],
    [{ kind: "base_moved" }, { kind: "base_moved" }],
    [{ kind: "unknown" }, { kind: "unknown" }],
  ])("reads the trigger %j", async (wire, parsed) => {
    expect((await read({ trigger: wire })).workloads[0]?.trigger).toEqual(parsed);
  });

  it("has no trigger for a run that is not a revision", async () => {
    expect((await read({ trigger: null })).workloads[0]?.trigger).toBeNull();
  });

  it("refuses a trigger of a kind it does not know, or without what its kind carries", async () => {
    for (const trigger of [{ kind: "tired" }, { kind: "gate_failed" }, { kind: "review_blocked", lens: "spec" }, { kind: "checks_failed", checks: "rust" }]) {
      await expect(createClient(respond(200, ticketWith({ trigger }))).ticket("o/r", 12)).rejects.toBeInstanceOf(ApiError);
    }
  });

  it("reads the commit a run pushed, or none", async () => {
    const sha = "a".repeat(40);
    expect((await read({ pushed: { sha, url: `https://github.com/o/r/commit/${sha}` } })).workloads[0]?.pushed).toEqual({ sha, url: `https://github.com/o/r/commit/${sha}` });
    expect((await read({ pushed: null })).workloads[0]?.pushed).toBeNull();
    await expect(createClient(respond(200, ticketWith({ pushed: { sha } }))).ticket("o/r", 12)).rejects.toBeInstanceOf(ApiError);
  });

  it("reads what each run spent, with its tokens by kind, and whether it goes on", async () => {
    expect((await read({})).workloads[0]?.spend).toEqual({
      usd: 0.11,
      tokens: 250000,
      tokensByKind: { input: 1, output: 2, cacheCreation: 3, cacheRead: 4 },
      running: true,
    });
    await expect(createClient(respond(200, ticketWith({ spend: { usd: 1 } }))).ticket("o/r", 12)).rejects.toBeInstanceOf(ApiError);
  });

  it("reads when a person approved the ticket and when it merged, a board row's as well", async () => {
    const ticket = await read({});
    expect([ticket.approvedAt, ticket.mergedAt]).toEqual(["2026-12-01T00:00:00Z", "2026-12-02T10:30:00.000000Z"]);
    const rows = await createClient(
      respond(200, { tickets: [{ repository: "o/r", number: 1, title: null, workloads: 0, settled_at: null, latest: null, runs: [], spend_usd: 0, needs: null, approved_at: "2026-12-01T00:00:00Z", merged_at: null }] }),
    ).tickets();
    expect([rows[0]?.approvedAt, rows[0]?.mergedAt]).toEqual(["2026-12-01T00:00:00Z", null]);
  });
});

describe("what the review effort says of each finding", () => {
  const lens = (finding: Record<string, unknown>) => ({
    local_rounds: 0,
    reviews: 2,
    revisions: 1,
    lenses: [{ lens: "security", reviews: 2, found: 1, resolved: 1, remaining: 0, findings: [{ title: "leaks a key", severity: "high", blocking: true, state: "resolved", ...finding }] }],
  });
  const whole = {
    location: { path: "lib/a.ex", line: 12 },
    evidence: "the key is logged",
    revision: "stop logging it",
    raised_round: 1,
    rounds: [1],
    fixed_round: 2,
    comment_url: "https://github.test/o/r/pull/9#issuecomment-1",
  };

  it("reads where it is, what raised it, which rounds made it, the round that fixed it and its comment", async () => {
    const effort = await createClient(respond(200, lens(whole))).reviewEffort("o/r", 1);

    expect(effort.lenses[0]?.findings[0]).toEqual({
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
      commentUrl: "https://github.test/o/r/pull/9#issuecomment-1",
    });
  });

  it("leaves out what the record does not have, and refuses a finding without its rounds", async () => {
    const bare = { ...whole, location: null, evidence: null, revision: null, fixed_round: null, comment_url: null };
    const effort = await createClient(respond(200, lens(bare))).reviewEffort("o/r", 1);
    expect(effort.lenses[0]?.findings[0]).toMatchObject({ location: null, evidence: null, revision: null, fixedRound: null, commentUrl: null });

    await expect(createClient(respond(200, lens({ ...whole, rounds: undefined }))).reviewEffort("o/r", 1)).rejects.toBeInstanceOf(ApiError);
  });
});

describe("what prompted each verdict, and what changed since the one before", () => {
  const verdict = (extra: Record<string, unknown>) => ({
    workload: "w",
    at: "2026-12-01T00:00:00Z",
    trigger: { kind: "scheduled" },
    changes: null,
    verdict: { verdict: "owed", requirements: [{ status: "not_met", text: "a", gap: "the line", settled_by: "evidence", evidence: { kind: "code", where: "a.rs:1" } }] },
    ...extra,
  });
  const read = (extra: Record<string, unknown>) => createClient(respond(200, { verdicts: [verdict(extra)] })).verdicts("o/r", 1);

  it.each([
    [{ kind: "merged", pullRequest: "9" }, { kind: "merged", pullRequest: "9" }],
    [{ kind: "merged" }, { kind: "merged", pullRequest: null }],
    [{ kind: "scheduled" }, { kind: "scheduled" }],
    [{ kind: "reapproved" }, { kind: "reapproved" }],
    [{ kind: "rolled_up" }, { kind: "rolled_up" }],
    [{ kind: "unknown" }, { kind: "unknown" }],
  ])("reads the trigger %j", async (wire, parsed) => {
    expect((await read({ trigger: wire }))[0]?.trigger).toEqual(parsed);
  });

  it("refuses a trigger it does not know, or none", async () => {
    await expect(read({ trigger: { kind: "boredom" } })).rejects.toBeInstanceOf(ApiError);
    await expect(read({ trigger: null })).rejects.toBeInstanceOf(ApiError);
  });

  it("reads what changed in each requirement, or none for the first verdict", async () => {
    expect((await read({}))[0]?.changes).toBeNull();
    const kinds = ["newly_met", "newly_unmet", "unchanged_met", "unchanged_unmet", "new", "removed"] as const;
    const changes = kinds.map((change) => ({ text: change, change }));
    expect((await read({ changes }))[0]?.changes).toEqual(changes);
    await expect(read({ changes: [{ text: "a", change: "improved" }] })).rejects.toBeInstanceOf(ApiError);
    await expect(read({ changes: [{ change: "new" }] })).rejects.toBeInstanceOf(ApiError);
  });

  it("reads the gap and who settles a requirement, and the place of its evidence", async () => {
    expect((await read({}))[0]?.requirements[0]).toEqual({
      status: "not_met",
      text: "a",
      evidenceKind: "code",
      evidence: "a.rs:1",
      gap: "the line",
      settledBy: "evidence",
      writtenStatus: null,
    });
  });

  it("reads what could not be checked, and what the judge wrote where the control plane reads it differently", async () => {
    const [plain] = await read({});
    expect(plain).toMatchObject({ couldNotCheck: [], writtenVerdict: null });

    const [read_] = await read({
      verdict: {
        verdict: "cannot_judge",
        written_verdict: "not_met",
        could_not_check: ["GitHub: no gh", 7, ""],
        requirements: [{ status: "cannot_judge", written_status: "not_met", text: "a", gap: "x", settled_by: "evidence" }],
      },
    });
    expect(read_).toMatchObject({ verdict: "cannot_judge", writtenVerdict: "not_met", couldNotCheck: ["GitHub: no gh"] });
    expect(read_?.requirements[0]).toMatchObject({ status: "cannot_judge", writtenStatus: "not_met" });
  });
});

describe("what a verdict says is owed", () => {
  const wire = (owed: unknown) => ({
    workload: "w",
    at: "2026-12-01T00:00:00Z",
    trigger: { kind: "scheduled" },
    changes: null,
    verdict: { verdict: "owed", requirements: [], ...(owed === undefined ? {} : { owed }) },
  });
  const read = async (owed: unknown) => (await createClient(respond(200, { verdicts: [wire(owed)] })).verdicts("o/r", 1))[0]!.owed;

  it("reads each item as the agent wrote it: what, the command, when, what settles it, how it arrives and who does what", async () => {
    expect(
      await read([
        { what: "a day of soak", run: "make soak", when: "the deploy is a day old", settled_by: "no errors in a day", arrival: "needs_action", action: { do: "start the soak", who: "the maintainer" } },
        { what: "the measurement", run: "make measure", when: "after the next release", settled_by: "under 200ms", arrival: "arrives" },
      ]),
    ).toEqual([
      { what: "a day of soak", run: "make soak", when: "the deploy is a day old", settledBy: "no errors in a day", arrival: "needs_action", actionDo: "start the soak", actionWho: "the maintainer" },
      { what: "the measurement", run: "make measure", when: "after the next release", settledBy: "under 200ms", arrival: "arrives", actionDo: null, actionWho: null },
    ]);
  });

  it("has none for a verdict that lists none, and leaves out what an item lacks, as one judged before arrival was recorded does", async () => {
    expect(await read(undefined)).toEqual([]);
    expect(await read([{ what: "old", run: "x", when: "y", settled_by: "z", arrival: "" }])).toEqual([
      { what: "old", run: "x", when: "y", settledBy: "z", arrival: null, actionDo: null, actionWho: null },
    ]);
    expect(await read([{ run: "no words for it" }])).toEqual([]);
  });
});

describe("what ran a run", () => {
  const run = {
    id: "a",
    kind: "implementation",
    state: "completed",
    approved_by: "o",
    created_at: "2026-12-01T00:00:00Z",
    started_at: null,
    finished_at: null,
    spend: { usd: 0, tokens: 0, tokens_by_kind: { input: 0, output: 0, cache_creation: 0, cache_read: 0 }, running: false },
  };
  const read = async (provenance: unknown) =>
    (await createClient(respond(200, { repository: "o/r", number: 1, title: null, url: null, pull_request: null, workloads: [{ ...run, provenance }], spend: { totals: {}, by_kind: {}, workloads: 0 } })).ticket("o/r", 1))!
      .workloads[0]!.provenance;

  it("reads the control plane's commit and release and the executor's release, build, skills and lenses", async () => {
    const sha = "b".repeat(40);
    const provenance = await read({
      control_plane: { known: true, commit: "c0ffee", commit_time: "2026-12-01T08:00:00Z", athenaeum_ref: "v1.0.0" },
      executor: { known: true, athenaeum_tag: "v0.26.1", athenaeum_commit: "a".repeat(40), commit: sha, commit_time: "2026-12-02T09:00:00Z", skills: ["tdd"], lenses: ["elixir"] },
    });

    expect(provenance).toEqual({
      controlPlane: { known: true, commit: "c0ffee", commitTime: "2026-12-01T08:00:00Z", athenaeumRef: "v1.0.0" },
      executor: { known: true, athenaeumTag: "v0.26.1", athenaeumCommit: "a".repeat(40), commit: sha, commitTime: "2026-12-02T09:00:00Z", skills: ["tdd"], lenses: ["elixir"], releaseUrl: null, skillFiles: [] },
    });
  });

  it("reads the release page, the worker that ran it, and each skill with its hash, how it was used and where its text is", async () => {
    const files = [
      { name: "tdd", sha256: "f00dfeed".repeat(8), use: "loaded", url: "https://github.com/o/athenaeum/blob/v0.26.1/skills/tdd/SKILL.md", judgement: { verdict: "followed", evidence: "I wrote the test first." } },
      { name: "baseline", sha256: null, use: null, url: null },
      { name: "odd", sha256: "ab", use: "reticulated", url: null, judgement: null },
    ];
    const ticket = await createClient(
      respond(200, {
        repository: "o/r",
        number: 1,
        title: null,
        url: null,
        pull_request: null,
        workloads: [
          {
            ...run,
            worker: "mac-studio",
            provenance: {
              control_plane: { known: false },
              executor: { known: true, athenaeum_tag: "v0.26.1", skills: ["tdd"], lenses: [], release_url: "https://github.com/o/athenaeum/releases/tag/v0.26.1", skill_files: files },
            },
          },
        ],
        spend: { totals: {}, by_kind: {}, workloads: 0 },
      }),
    ).ticket("o/r", 1);

    const [first] = ticket!.workloads;
    expect(first!.worker).toBe("mac-studio");
    expect(first!.provenance.executor).toMatchObject({
      known: true,
      releaseUrl: "https://github.com/o/athenaeum/releases/tag/v0.26.1",
      skillFiles: [
        { name: "tdd", sha256: "f00dfeed".repeat(8), use: "loaded", url: "https://github.com/o/athenaeum/blob/v0.26.1/skills/tdd/SKILL.md", judgement: { verdict: "followed", evidence: "I wrote the test first." } },
        { name: "baseline", sha256: null, use: null, url: null, judgement: null },
        { name: "odd", sha256: "ab", use: null, url: null, judgement: null },
      ],
    });
  });

  it("reads a part kept without it as not known, and what a known part lacks as nothing", async () => {
    expect(await read({ control_plane: { known: false }, executor: { known: false } })).toEqual({ controlPlane: { known: false }, executor: { known: false } });
    expect((await read({ control_plane: { known: true }, executor: { known: true, skills: [], lenses: [] } })).executor).toEqual({
      known: true,
      athenaeumTag: null,
      athenaeumCommit: null,
      commit: null,
      commitTime: null,
      skills: [],
      lenses: [],
      releaseUrl: null,
      skillFiles: [],
    });
  });

  it("refuses a run without it", async () => {
    await expect(read(undefined)).rejects.toBeInstanceOf(ApiError);
    await expect(read({ control_plane: { known: false } })).rejects.toBeInstanceOf(ApiError);
    await expect(read({ control_plane: { known: false }, executor: { known: true, skills: "tdd", lenses: [] } })).rejects.toBeInstanceOf(ApiError);
  });
});

describe("a link the control plane sends", () => {
  const unsafe = "javascript:alert(1)";
  const run = {
    id: "a",
    kind: "implementation",
    state: "completed",
    approved_by: "o",
    created_at: "2026-12-01T00:00:00Z",
    started_at: null,
    finished_at: null,
    spend: { usd: 0, tokens: 0, tokens_by_kind: { input: 0, output: 0, cache_creation: 0, cache_read: 0 }, running: false },
    provenance: {
      control_plane: { known: false },
      executor: { known: true, athenaeum_tag: "v1", skills: [], lenses: [], release_url: unsafe, skill_files: [{ name: "tdd", sha256: null, use: null, url: unsafe }] },
    },
    branch: { name: "heph/1", url: unsafe },
    pushed: { sha: "a".repeat(40), url: unsafe },
  };
  const ticket = {
    repository: "o/r",
    number: 1,
    title: "T",
    url: unsafe,
    pull_request: { number: 5, url: unsafe, state: "open", checks: "none" },
    workloads: [run],
    spend: { totals: {}, by_kind: {}, workloads: 0 },
  };

  it("is kept when it is a web address and dropped to none when it is not one", () => {
    expect(webUrl("https://github.com/o/r/pull/5")).toBe("https://github.com/o/r/pull/5");
    expect(webUrl("http://localhost:4000/x")).toBe("http://localhost:4000/x");
    for (const bad of [unsafe, "data:text/html,x", "/relative", "not a url", "", 5, null, undefined]) expect(webUrl(bad)).toBeNull();
  });

  it("is none on a ticket, its pull request, its branch, its commit, its release and its skills when it is not a web address", async () => {
    const read = (await createClient(respond(200, ticket)).ticket("o/r", 1))!;
    const [first] = read.workloads;
    expect(read.url).toBeNull();
    expect(read.pullRequest).toEqual({ number: 5, url: null, state: "open", checks: "none" });
    expect(first?.branch).toEqual({ name: "heph/1", url: null });
    expect(first?.pushed).toEqual({ sha: "a".repeat(40), url: null });
    expect(first?.provenance.executor).toMatchObject({ releaseUrl: null, skillFiles: [{ name: "tdd", url: null }] });
  });

  it("is none on a finding's comment when it is not a web address", async () => {
    const body = { local_rounds: 0, reviews: 1, revisions: 0, lenses: [{ lens: "security", reviews: 1, found: 1, resolved: 0, remaining: 1, findings: [{ title: "t", severity: "high", blocking: true, state: "remaining", location: null, evidence: null, revision: null, raised_round: 1, rounds: [1], fixed_round: null, comment_url: unsafe }] }] };
    const effort = await createClient(respond(200, body)).reviewEffort("o/r", 1);
    expect(effort.lenses[0]?.findings[0]?.commentUrl).toBeNull();
  });
});
