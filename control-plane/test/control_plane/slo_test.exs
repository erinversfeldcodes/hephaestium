defmodule ControlPlane.SloTest do
  @moduledoc """
  The service-level indicators: each is computed from what the control plane kept over a stated
  window, against an objective, and says how much of its budget is left. Where too little was
  kept to say, it says unknown and why, and never a figure.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{LivenessBeat, PullRequest, Repo, Slo, SpendEntry, Workload, Workloads}

  @to ~U[2026-12-05 12:00:00.000000Z]
  @from ~U[2026-11-21 12:00:00.000000Z]

  defp hours_before(hours), do: DateTime.add(@to, -round(hours * 3600), :second)

  # A run of this ticket that started `ago` hours before the end of the window and lasted `minutes`.
  defp ran(ticket, ago, minutes, state \\ "completed", options \\ []) do
    {:ok, created} =
      workload()
      |> put_in(["ticket", "number"], Integer.to_string(ticket))
      |> Map.put("id", Ecto.UUID.generate())
      |> then(fn w -> if k = options[:kind], do: Map.put(w, k, %{}), else: w end)
      |> Workloads.create()

    started = hours_before(ago)

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [
        state: state,
        reason: options[:reason],
        started_at: started,
        finished_at: DateTime.add(started, minutes * 60, :second),
        inserted_at: options[:queued] || started,
        record: options[:record]
      ]
    )

    created.id
  end

  defp indicator(report, key), do: Enum.find(report.indicators, &(&1.key == key))
  defp report(objectives \\ %{}), do: Slo.report(@from, @to, objectives)

  describe "the share of runs that deliver" do
    test "is the completed change runs over those that ended, with the budget the objective leaves" do
      for n <- 1..8, do: ran(n, 5, 10)
      for n <- 9..10, do: ran(n, 5, 10, "failed", reason: "the tests failed")

      # What is not a change, or did not end for a reason of the work, is not counted.
      ran(11, 5, 10, "failed", kind: "review")
      ran(12, 5, 10, "cancelled")
      ran(13, 5, 10, "limited")
      # Nor is a run outside the window.
      ran(14, 24 * 20, 10, "failed")

      delivery = indicator(report(%{delivery: 0.8}), "delivery")

      assert delivery.sample == 10
      assert delivery.value == 0.8
      assert delivery.status == "ok"
      assert delivery.budget.allowed == 2.0
      assert delivery.budget.used == 2
      assert delivery.budget.remaining_share == 0.0
    end

    test "a revision that ended blocked is not a run that failed to deliver, nor wasted time" do
      for n <- 1..8, do: ran(n, 5, 10)
      for n <- 9..10, do: ran(n, 5, 10, "blocked", kind: "revision", reason: "a person is asked")

      delivery = indicator(report(%{delivery: 0.8}), "delivery")
      waste = indicator(report(), "waste")

      assert delivery.sample == 8
      assert delivery.budget.used == 0
      assert waste.value == 0.0
    end

    test "burns the budget when more runs fail than the objective allows, and says what to look at" do
      for n <- 1..8, do: ran(n, 5, 10)
      for n <- 9..11, do: ran(n, 5, 10, "timed_out", reason: "ran out of time")

      delivery = indicator(report(%{delivery: 0.8}), "delivery")

      assert delivery.status == "burnt"
      assert delivery.budget.used == 3
      assert delivery.budget.remaining < 0
      assert Enum.any?(delivery.look_at, &(&1 =~ "3 runs timed out"))
      assert Enum.sort(Enum.map(delivery.tickets, & &1.number)) == [9, 10, 11]
    end

    test "is unknown with fewer runs than it takes to say, and says how many there were" do
      for n <- 1..3, do: ran(n, 5, 10, "failed")

      delivery = indicator(report(), "delivery")

      assert delivery.status == "unknown"
      assert delivery.value == nil
      assert delivery.unknown =~ "3 runs"
      assert delivery.unknown =~ "5"
    end
  end

  describe "the edges of the window and of the objectives" do
    test "a run that started in the first instant of the window is in it, and one that started in the last is not" do
      for n <- 1..5, do: ran(n, 5, 10)
      ran(6, 14 * 24, 10, "failed")
      ran(7, 0, 10, "failed")

      delivery = indicator(report(%{delivery: 0.8}), "delivery")

      assert delivery.sample == 6
      assert delivery.budget.used == 1
    end

    test "a ticket merged exactly at the hours is met, and one a second after is missed" do
      for n <- 1..5, do: merged(n, 100, 24)
      merged(6, 100, 24.0003)

      merge = indicator(report(%{merge: 0.8, merge_hours: 24}), "merge")

      assert merge.sample == 6
      assert merge.budget.used == 1
      assert [%{number: 6}] = merge.tickets
    end

    test "a ticket approved exactly the hours before the window's end and not merged is not yet overdue, and one a second older is" do
      for n <- 1..5, do: merged(n, 100, 3)
      ran(6, 24, 10)
      ran(7, 24.0003, 10)

      merge = indicator(report(%{merge: 0.8, merge_hours: 24}), "merge")

      assert merge.sample == 6
      assert [%{number: 7}] = merge.tickets
    end

    test "worker time wasted exactly at the objective is within it, and a second more is not" do
      for n <- 1..8, do: ran(n, 10, 10)
      for n <- 9..10, do: ran(n, 10, 10, "failed", reason: "the tests failed")

      # 1200 of 6000 seconds.
      assert %{status: "ok", budget: %{allowed: 1200.0, used: 1200}} =
               indicator(report(%{waste: 0.2}), "waste")

      assert %{status: "burnt"} = indicator(report(%{waste: 0.1999}), "waste")
    end

    test "a budget of nothing left is all used by one failure, and not by none" do
      for n <- 1..5, do: ran(n, 5, 10)

      assert %{status: "ok", budget: %{allowed: +0.0, remaining_share: 1.0}} =
               indicator(report(%{delivery: 1.0}), "delivery")

      ran(6, 5, 10, "failed", reason: "the tests failed")

      assert %{status: "burnt", budget: %{remaining_share: -1.0}} =
               indicator(report(%{delivery: 1.0}), "delivery")
    end
  end

  describe "the time from approval to merge" do
    defp merged(ticket, approved_ago, merged_after_hours, options \\ []) do
      id = ran(ticket, approved_ago, 10, "completed", options)

      Repo.update_all(from(w in Workload, where: w.id == ^id),
        set: [record: %{"pullRequest" => %{"number" => "#{ticket + 1000}", "url" => "u"}}]
      )

      Repo.insert!(%PullRequest{
        repository: "erinversfeldcodes/gazebolang",
        number: ticket + 1000,
        url: "u",
        state: "merged",
        checks: "passing",
        changed_at: DateTime.add(hours_before(approved_ago), round(merged_after_hours * 3600)),
        refreshed_at: @to
      })

      id
    end

    test "counts a ticket merged within the hours as met, later as missed, and one still waiting past them as missed" do
      for n <- 1..5, do: merged(n, 100, 3)
      merged(6, 100, 30)

      # Approved long ago and not merged: missed. Approved an hour ago and not merged: not yet either.
      ran(7, 100, 10)
      ran(8, 1, 10)

      merge = indicator(report(%{merge: 0.8, merge_hours: 24}), "merge")

      assert merge.sample == 7
      assert merge.budget.used == 2
      assert_in_delta merge.value, 5 / 7, 1.0e-9
      assert merge.status == "burnt"
      assert Enum.any?(merge.tickets, &(&1.number == 7))
    end

    test "leaves out a ticket that was closed without being merged" do
      for n <- 1..5, do: merged(n, 100, 3)
      id = ran(9, 100, 10)
      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [ticket_closed_at: @to])

      assert indicator(report(), "merge").sample == 5
    end
  end

  describe "the share of worker time wasted, by cause" do
    test "is the time of runs that failed, timed out, were lost or cancelled, over all the time, and names the biggest cause" do
      ran(1, 10, 60)
      ran(2, 9, 60)
      ran(3, 8, 60, "timed_out")
      ran(4, 7, 30, "failed", reason: "the executor was lost")
      ran(5, 6, 15, "failed", reason: "the tests failed")
      ran(6, 5, 15, "cancelled")
      ran(7, 4, 30)
      ran(8, 3, 30)

      waste = indicator(report(%{waste: 0.3}), "waste")

      # 120 of 300 minutes: 60 timed out, 30 lost, 15 failed, 15 cancelled.
      assert waste.sample == 8
      assert_in_delta waste.value, 120 / 300, 1.0e-9
      assert waste.status == "burnt"

      assert waste.causes == %{
               "timed out" => 3600,
               "lost" => 1800,
               "failed" => 900,
               "cancelled" => 900
             }

      assert Enum.any?(waste.look_at, &(&1 =~ "timed out" and &1 =~ "1.0 hours"))
    end
  end

  describe "the availability of the control plane" do
    defp beats(from, to) do
      for at <-
            Stream.iterate(from, &DateTime.add(&1, 300))
            |> Enum.take_while(&(DateTime.compare(&1, to) == :lt)),
          do: LivenessBeat.note(at)
    end

    test "is unknown while nothing has been recorded, and says so" do
      availability = indicator(report(), "availability")

      assert availability.status == "unknown"
      assert availability.unknown =~ "no mark"
    end

    test "is unknown until a day has been watched" do
      beats(hours_before(5), @to)

      availability = indicator(report(), "availability")

      assert availability.status == "unknown"
      assert availability.unknown =~ "5 hours"
    end

    test "is the five minutes with a mark over those since the first, and names the longest gap" do
      # Two days watched, with a three hour gap: 36 of 576 five-minute marks missing.
      beats(hours_before(48), hours_before(20))
      beats(hours_before(17), @to)

      availability = indicator(report(%{availability: 0.99}), "availability")

      assert availability.sample == 576
      assert_in_delta availability.value, 1 - 36 / 576, 1.0e-9
      assert availability.status == "burnt"
      assert Enum.any?(availability.look_at, &(&1 =~ "3.0 hours"))
      assert availability.cannot_know =~ "outside"
    end
  end

  describe "the spend for each ticket delivered" do
    defp spent_on(ticket, usd) do
      id = ran(ticket, 30, 10)

      Repo.insert!(%SpendEntry{
        workload_id: id,
        step: 0,
        kind: "implementation",
        unit: "usd",
        source: "reported",
        amount: usd,
        repository: "erinversfeldcodes/gazebolang",
        ticket_number: ticket,
        occurred_at: hours_before(30),
        recorded_at: @to
      })
    end

    test "is the dollars spent in the window, on tickets that merged or not, over the tickets merged" do
      for n <- 1..5 do
        spent_on(n, 4.0)

        Repo.insert!(%PullRequest{
          repository: "erinversfeldcodes/gazebolang",
          number: n + 1000,
          url: "u#{n}",
          state: "merged",
          checks: "passing",
          changed_at: hours_before(20),
          refreshed_at: @to
        })

        Repo.update_all(from(w in Workload, where: w.ticket_number == ^n),
          set: [record: %{"pullRequest" => %{"number" => "#{n + 1000}", "url" => "u#{n}"}}]
        )
      end

      spent_on(6, 30.0)

      spend = indicator(report(%{spend_usd: 10.0}), "spend")

      assert spend.sample == 5
      assert spend.value == 10.0
      assert spend.budget.allowed == 50.0
      assert spend.budget.used == 50.0
      assert spend.status == "ok"
      assert [%{number: 6} | _] = spend.tickets
    end

    test "is unknown when too few tickets merged, and says what was spent" do
      spent_on(1, 4.0)

      spend = indicator(report(), "spend")

      assert spend.status == "unknown"
      assert spend.unknown =~ "0 tickets"
      assert spend.unknown =~ "4.00"
    end
  end

  test "every indicator carries what it measures, its objective and what it cannot know" do
    for i <- report().indicators do
      assert is_binary(i.name) and is_binary(i.measures) and is_binary(i.objective)
      assert is_binary(i.cannot_know)
    end

    assert Enum.map(report().indicators, & &1.key) == ~w(delivery merge waste availability spend)
  end
end
