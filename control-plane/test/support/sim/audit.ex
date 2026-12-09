defmodule ControlPlane.Sim.Audit do
  @moduledoc """
  The audit of a simulated history, written as code that reads the database after a run (and,
  for the checks that need an instant, during it). Each check answers one hypothesis, stated in
  `docs/simulation.md` before the harness was built, with a list of violations: an empty list is
  a hypothesis that held, and a hypothesis is only trusted once its check has been shown to
  fail on a planted fault (`test/sim/audit_test.exs`).

  The database is read as it is. What the workers did and what the code host holds come from
  `ControlPlane.Sim.Journal` and `ControlPlane.Sim.GitHub.truth/0`, because the database cannot
  say what a dead worker meant to do or what GitHub would show.
  """

  alias ControlPlane.{Repo, Sim.Journal}

  @live "('preparing', 'running', 'gating')"
  @ended ~w(completed failed cancelled not_needed blocked timed_out)

  @hypotheses [
    one_delivery_per_epic: "At most one delivery workload exists for each epic.",
    no_lease_past_expiry:
      "No lease is held, and no request is accepted, past its expiry, whether or not a sweep has noticed.",
    no_ticket_with_two_live_runs:
      "No ticket has two live runs at once, at any instant of the history.",
    merges_recorded_once:
      "Every merged change is recorded once, as merged, and every pull request opened is one on the code host.",
    red_main_answered_once:
      "Every merge that turns the default branch red is followed by exactly one revert or exactly one notice.",
    spend_counted_once:
      "What a run spent is in the ledger once, and what no run reported is not.",
    no_lost_workload:
      "Every workload that was made ends in a terminal state: none is left claimed, queued or pushed."
  ]

  @doc "The hypotheses, as `{id, statement}`, in the order they are written in the document."
  def hypotheses, do: @hypotheses

  @doc "Run every check that reads the finished history. Returns `[%{hypothesis:, detail:}]`."
  def run(truth) do
    one_delivery_per_epic() ++
      no_lease_past_expiry() ++
      no_ticket_with_two_live_runs(:history) ++
      merges_recorded_once(truth) ++
      red_main_answered_once(truth) ++
      spend_counted_once() ++
      no_lost_workload()
  end

  @doc "The checks that are about an instant: run after every tick as well as at the end."
  def sample, do: no_ticket_with_two_live_runs(:instant)

  # --- one delivery per epic ------------------------------------------------------------

  def one_delivery_per_epic do
    for [repository, number, count] <-
          rows("""
          SELECT repository, ticket_number, count(*) FROM workloads
           WHERE assembly_branch IS NOT NULL
           GROUP BY repository, ticket_number HAVING count(*) > 1
          """) do
      violation(
        :one_delivery_per_epic,
        "epic #{repository}##{number} has #{count} delivery workloads"
      )
    end
  end

  # --- leases ---------------------------------------------------------------------------

  def no_lease_past_expiry do
    held =
      for [id, token, expired] <-
            rows("""
            SELECT l.workload_id::text, l.token_id::text, to_char(l.expires_at, 'HH24:MI:SS.US')
              FROM workload_leases l WHERE l.active AND l.expires_at <= now()
            """) do
        violation(
          :no_lease_past_expiry,
          "workload #{id} is still held by token #{String.slice(token, 0, 8)}, whose lease ended at #{expired}"
        )
      end

    accepted =
      for %{ok_after_expiry: true} = entry <- Journal.all(:request) do
        violation(
          :no_lease_past_expiry,
          "the control plane accepted #{entry.op} of workload #{entry.workload} from worker #{entry.worker} after its lease ended"
        )
      end

    held ++ accepted
  end

  # --- one live run for a ticket ----------------------------------------------------------

  def no_ticket_with_two_live_runs(:instant) do
    for [repository, number, count] <-
          rows("""
          SELECT repository, ticket_number, count(*) FROM workloads
           WHERE state IN #{@live} AND NOT (workload ? 'review')
           GROUP BY repository, ticket_number HAVING count(*) > 1
          """) do
      violation(
        :no_ticket_with_two_live_runs,
        "ticket #{repository}##{number} has #{count} live runs at once"
      )
    end
  end

  # The whole history: two runs of one ticket whose time under way overlaps, from the claim to the
  # end. A run put back on the queue is not under way, so it does not count until it is claimed.
  def no_ticket_with_two_live_runs(:history) do
    for [a, b, repository, number] <-
          rows("""
          SELECT a.id::text, b.id::text, a.repository, a.ticket_number
            FROM workloads a JOIN workloads b
              ON a.repository = b.repository AND a.ticket_number = b.ticket_number AND a.id < b.id
           WHERE NOT (a.workload ? 'review') AND NOT (b.workload ? 'review')
             AND a.claimed_at IS NOT NULL AND b.claimed_at IS NOT NULL
             AND a.state <> 'queued' AND b.state <> 'queued'
             AND a.claimed_at < coalesce(b.finished_at, 'infinity')
             AND b.claimed_at < coalesce(a.finished_at, 'infinity')
          """) do
      violation(
        :no_ticket_with_two_live_runs,
        "runs #{a} and #{b} of ticket #{repository}##{number} were under way at the same time"
      )
    end
  end

  # --- merged changes ---------------------------------------------------------------------

  def merges_recorded_once(truth) do
    recorded =
      Map.new(
        rows("SELECT number, state, count(*) OVER (PARTITION BY number) FROM pull_requests"),
        fn [number, state, count] -> {number, {state, count}} end
      )

    merged =
      for {number, %{state: :merged}} <- truth.prs, do: number

    commits =
      Enum.frequencies(for %{pull_request: n} when is_integer(n) <- truth.main, do: n)

    missing =
      for number <- Enum.sort(merged),
          match?(nil, recorded[number]) or elem(recorded[number], 0) != "merged" do
        held =
          case recorded[number] do
            nil -> "not recorded at all"
            {state, _} -> "recorded as #{state}"
          end

        violation(:merges_recorded_once, "pull request #{number} merged and is #{held}")
      end

    phantom =
      for {number, {"merged", _}} <- recorded,
          truth.prs[number] == nil or truth.prs[number].state != :merged do
        violation(
          :merges_recorded_once,
          "pull request #{number} is recorded as merged and is not"
        )
      end

    twice =
      for {number, count} <- commits, count > 1 do
        violation(:merges_recorded_once, "pull request #{number} has #{count} merge commits")
      end

    # A workload that completed with a pull request names one the code host holds, and no two
    # workloads name the same.
    named =
      for [id, number] <-
            rows("""
            SELECT id::text, (record->'pullRequest'->>'number')::bigint FROM workloads
             WHERE record->'pullRequest'->>'number' IS NOT NULL
            """) do
        {id, number}
      end

    unknown =
      for {id, number} <- named, not Map.has_key?(truth.prs, number) do
        violation(
          :merges_recorded_once,
          "workload #{id} names pull request #{number}, which the code host does not hold"
        )
      end

    shared =
      named
      |> Enum.group_by(&elem(&1, 1), &elem(&1, 0))
      |> Enum.filter(fn {_, ids} -> length(ids) > 1 end)
      |> Enum.map(fn {number, ids} ->
        violation(
          :merges_recorded_once,
          "pull request #{number} is the pull request of #{length(ids)} workloads"
        )
      end)

    missing ++ phantom ++ twice ++ unknown ++ shared
  end

  # --- a red default branch -----------------------------------------------------------------

  def red_main_answered_once(truth) do
    reverts = Enum.frequencies(for %{reverted: sha} <- truth.main, do: sha)

    recorded_reverts =
      Map.new(
        rows("SELECT ref, count(*) FROM later_fixes WHERE kind = 'revert' GROUP BY ref"),
        &List.to_tuple/1
      )

    notices =
      Map.new(
        rows("""
        SELECT substring(subject from 10), count(*) FROM notice_claims
         WHERE subject LIKE 'main_red:%' AND ticket IS NOT NULL GROUP BY 1
        """),
        &List.to_tuple/1
      )

    # What the tracker was told: a ticket made for a sha, whatever the claims say.
    made =
      Enum.frequencies(
        for %{title: title} <- truth.tickets,
            [_, sha] <- [Regex.run(~r/main is red at ([0-9a-f]{40})/, title)],
            do: sha
      )

    revert_commits = for %{reverted: sha} = c <- truth.main, do: {sha, c.sha}

    for %{red: true, sha: sha} <- truth.main,
        r = Map.get(reverts, sha, 0),
        n = Map.get(notices, sha, 0),
        t = Map.get(made, sha, 0),
        not ((r == 1 and n == 0 and t == 0) or (r == 0 and n == 1 and t == 1)) do
      violation(
        :red_main_answered_once,
        "the merge #{String.slice(sha, -6, 6)} turned the default branch red and has #{r} reverts, #{n} notice claims and #{t} notice tickets"
      )
    end ++
      for {sha, revert_sha} <- revert_commits,
          reds = Enum.find(truth.main, &(&1.sha == sha)),
          reds.red,
          Map.get(recorded_reverts, revert_sha, 0) != 1 do
        violation(
          :red_main_answered_once,
          "the revert #{String.slice(revert_sha, -6, 6)} is recorded #{Map.get(recorded_reverts, revert_sha, 0)} times, not once"
        )
      end
  end

  # --- spend (the ledger is append-only, so rows of earlier runs stay; only this run's are read) -----------------------------------------------------------------------------------

  def spend_counted_once do
    reported =
      Enum.reduce(Journal.all(:record_accepted), %{}, fn entry, acc ->
        Map.update(acc, entry.workload, entry.amount, &(&1 + entry.amount))
      end)

    kept =
      Map.new(
        rows("""
        SELECT workload_id::text, sum(amount) FROM spend_entries
         WHERE workload_id IN (SELECT id FROM workloads) GROUP BY workload_id
        """),
        fn [id, amount] -> {id, amount} end
      )

    for id <- Enum.uniq(Map.keys(reported) ++ Map.keys(kept)),
        want = Map.get(reported, id, 0.0),
        got = Map.get(kept, id, 0.0),
        abs(want - got) > 0.000001 do
      violation(
        :spend_counted_once,
        "workload #{id} reported #{want} and the ledger holds #{got}"
      )
    end
  end

  # --- no workload is lost ------------------------------------------------------------------------

  def no_lost_workload do
    for [id, state, ticket] <-
          rows("SELECT id::text, state, ticket_number FROM workloads ORDER BY inserted_at, id"),
        state not in @ended do
      violation(
        :no_lost_workload,
        "workload #{id} of ticket #{ticket} was made and is left #{state}"
      )
    end
  end

  # --- helpers ----------------------------------------------------------------------------------

  defp rows(sql), do: Repo.query!(sql).rows
  defp violation(hypothesis, detail), do: %{hypothesis: hypothesis, detail: detail}
end
