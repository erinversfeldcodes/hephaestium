defmodule ControlPlane.SpendMergedTest do
  @moduledoc """
  What each ticket whose pull request merged recently cost, read from the spend ledger and not
  from the board: a ticket counts once however many runs opened or revised its pull request, its
  spend is all it ever spent, on every day and in its own repository only, and a ticket with no
  dollars is merged and not known, never $0.
  """

  use ControlPlane.DataCase, async: false

  import ControlPlane.SpendFixtures
  import Ecto.Query

  alias ControlPlane.{PullRequest, Spend}

  @repo "erinversfeldcodes/gazebolang"
  @other "someone/else"
  @now ~U[2026-12-05 12:00:00.000000Z]

  # A run of a ticket that opened this pull request, spending these costs on this day.
  defp run(ticket, pull, costs, day, opts \\ []) do
    created = spent(ticket, costs, [at: "2026-#{day}T07:00:00Z"] ++ opts)
    repository = if opts[:repository], do: @other, else: @repo

    Repo.query!(
      "UPDATE workloads SET record = jsonb_set(record, '{pullRequest}', $1::jsonb) WHERE id = $2",
      [
        %{
          "url" => "https://github.com/#{repository}/pull/#{pull}",
          "number" => Integer.to_string(pull)
        },
        Ecto.UUID.dump!(created.id)
      ]
    )

    created
  end

  defp merged(pull, days_ago, repository \\ @repo) do
    Repo.insert!(
      %PullRequest{
        repository: repository,
        number: pull,
        url: "https://github.com/#{repository}/pull/#{pull}",
        state: "merged",
        checks: "passing",
        head_sha: String.duplicate("a", 40),
        changed_at: DateTime.add(@now, -days_ago * 86_400, :second),
        refreshed_at: @now
      },
      on_conflict: :replace_all,
      conflict_target: [:repository, :number]
    )
  end

  defp tickets(report), do: Map.new(report.tickets, &{{&1.repository, &1.number}, &1.usd})

  test "a ticket's cost is all it spent, on every day, and it counts once for two runs on one pull request" do
    run(12, 52, [usd(0.5)], "11-20")

    run(12, 52, [usd(0.25)], "11-28",
      revision: %{"pullRequestNumber" => "52", "branch" => "x", "attempt" => 1}
    )

    run(12, 52, [usd(0.25)], "12-02")
    merged(52, 2)

    report = Spend.merged_tickets(14, @now)

    assert report.merged == 1
    assert report.known == 1
    assert_in_delta tickets(report)[{@repo, 12}], 1.0, 1.0e-9
    assert_in_delta report.usd.total, 1.0, 1.0e-9
  end

  test "the same ticket number in two repositories is two tickets, each with its own spend" do
    run(12, 52, [usd(1.0)], "11-30")
    run(12, 7, [usd(4.0)], "11-30", repository: "owner/name")
    merged(52, 1)
    merged(7, 1, @other)

    report = Spend.merged_tickets(14, @now)

    assert report.merged == 2
    assert_in_delta tickets(report)[{@repo, 12}], 1.0, 1.0e-9
    assert_in_delta tickets(report)[{@other, 12}], 4.0, 1.0e-9
    assert_in_delta report.usd.total, 5.0, 1.0e-9
    assert_in_delta report.usd.mean, 2.5, 1.0e-9
    assert_in_delta report.usd.median, 2.5, 1.0e-9
  end

  test "a pull request merged before the window, and one not merged, are not in it" do
    run(12, 52, [usd(1.0)], "11-30")
    run(13, 53, [usd(1.0)], "11-30")
    run(14, 54, [usd(1.0)], "11-30")
    merged(52, 20)
    merged(53, 13)
    Repo.update_all(from(p in PullRequest, where: p.number == 54), set: [state: "open"])

    Repo.insert!(
      %PullRequest{
        repository: @repo,
        number: 54,
        url: "u",
        state: "open",
        checks: "none",
        head_sha: "a",
        changed_at: @now,
        refreshed_at: @now
      },
      on_conflict: :nothing
    )

    report = Spend.merged_tickets(14, @now)

    assert Map.keys(tickets(report)) == [{@repo, 13}]
  end

  test "a pull request merged exactly at the start of the window and one merged at this instant are both in it" do
    run(12, 52, [usd(1.0)], "11-30")
    run(13, 53, [usd(1.0)], "11-30")
    run(14, 54, [usd(1.0)], "11-30")
    merged(52, 14)
    merged(53, 0)
    merged(54, 14)

    Repo.update_all(from(p in PullRequest, where: p.number == 54),
      set: [changed_at: DateTime.add(@now, -14 * 86_400 - 1, :second)]
    )

    report = Spend.merged_tickets(14, @now)

    assert Map.keys(tickets(report)) == [{@repo, 12}, {@repo, 13}]
  end

  test "a merged ticket that spent only tokens is merged and not known, and is not a ticket of $0" do
    run(12, 52, [usd(2.0)], "11-30")
    run(13, 53, [tokens(9_000.0)], "11-30")
    merged(52, 1)
    merged(53, 1)

    report = Spend.merged_tickets(14, @now)

    assert report.merged == 2
    assert report.known == 1
    assert Map.keys(tickets(report)) == [{@repo, 12}]
    assert_in_delta report.usd.median, 2.0, 1.0e-9
  end

  test "with nothing merged there are no figures, and the days it looked at are said" do
    assert %{merged: 0, known: 0, usd: nil, tickets: [], days: 14} =
             Spend.merged_tickets(14, @now)
  end

  test "the median is of the tickets, not of their runs" do
    for {ticket, usd} <- [{1, 1.0}, {2, 2.0}, {3, 30.0}] do
      run(ticket, 50 + ticket, [usd(usd / 2)], "11-30")
      run(ticket, 50 + ticket, [usd(usd / 2)], "12-01")
      merged(50 + ticket, 1)
    end

    report = Spend.merged_tickets(14, @now)

    assert_in_delta report.usd.median, 2.0, 1.0e-9
    assert_in_delta report.usd.mean, 11.0, 1.0e-9
  end

  describe "the overview's days and repositories" do
    test "each sum to the same total, a unit on its own" do
      run(12, 52, [usd(1.0), tokens(100.0)], "12-04")
      run(13, 53, [usd(2.0)], "12-04")
      run(12, 7, [usd(4.0), tokens(10.0)], "12-03", repository: "owner/name")

      overview = Spend.overview(28, @now)

      for unit <- ["usd", "tokens"] do
        by_day = overview.days |> Enum.map(&(&1.totals[unit] || 0.0)) |> Enum.sum()

        by_repository =
          overview.repositories |> Map.values() |> Enum.map(&(&1[unit] || 0.0)) |> Enum.sum()

        assert_in_delta by_day, overview.totals[unit], 1.0e-9
        assert_in_delta by_repository, overview.totals[unit], 1.0e-9
      end

      assert_in_delta overview.totals["usd"], 7.0, 1.0e-9
      assert_in_delta overview.totals["tokens"], 110.0, 1.0e-9
    end
  end
end
