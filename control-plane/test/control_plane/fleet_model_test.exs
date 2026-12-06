defmodule ControlPlane.FleetModelTest do
  @moduledoc """
  The fleet model: what a number of slots and a limit on open tickets would do, predicted from the
  recorded runs and checked against what then happened. Where the records are too few it predicts
  nothing, and says how many there were.

  The pure part (fitting and predicting from observations) is tried on observations written out;
  the reading of the records is tried on workloads kept in the database.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{FleetModel, PullRequest, Repo, SpendEntry, Workload, Workloads}

  @to ~U[2026-12-05 12:00:00.000000Z]

  defp at(days_before, minutes \\ 0),
    do: DateTime.add(@to, -round(days_before * 86_400) + minutes * 60, :second)

  # Observations of `n` runs a day apart in time, each lasting `minutes`, so that none shares the machine.
  defp lone_runs(n, minutes, over \\ [], first \\ 1) do
    for i <- first..(first + n - 1) do
      start = DateTime.add(~U[2026-11-25 00:00:00.000000Z], i * 3 * 3600, :second)

      Map.merge(
        %{
          id: Ecto.UUID.generate(),
          started_at: start,
          finished_at: DateTime.add(start, minutes * 60, :second),
          state: "completed",
          usd: 1.0
        },
        Map.new(over)
      )
    end
  end

  defp observed(runs, over \\ []) do
    Map.merge(
      %{
        from: ~U[2026-11-21 12:00:00.000000Z],
        to: @to,
        days: 14.0,
        runs: runs,
        arrivals: length(runs),
        delivered: [],
        reports_usd: true,
        idle_seconds: 0
      },
      Map.new(over)
    )
  end

  describe "with too little recorded" do
    test "predicts nothing, and says how many runs there were and how many it needs" do
      assert {:refused, %{sample: 19, needed: 20, reason: reason}} =
               FleetModel.fit(observed(lone_runs(19, 10)))

      assert reason =~ "19 runs"
      assert reason =~ "at least 20"
    end

    test "a report built on it has no prediction, and carries the refusal" do
      report = FleetModel.report(@to, 2, 1.5)

      assert report.prediction == nil
      assert report.constraints == nil
      assert report.refused.sample == 0
      assert report.observed.runs == 0
    end
  end

  describe "the fit" do
    test "reads the time a run takes, how often runs are queued, the dollars a run spent, and how many fail" do
      runs = lone_runs(18, 10) ++ lone_runs(2, 30, [state: "failed", usd: 3.0], 19)

      assert {:ok, model} = FleetModel.fit(observed(runs))

      assert_in_delta model.mean_seconds, (18 * 600 + 2 * 1800) / 20, 1.0e-6
      assert_in_delta model.arrivals_per_day, 20 / 14, 1.0e-9
      assert_in_delta model.usd_per_run, (18 * 1.0 + 2 * 3.0) / 20, 1.0e-9
      assert model.failure_share == 0.1

      # Runs that never shared the machine say nothing of what sharing costs, and the model says so.
      assert model.slowdown == 0.0
      assert model.slowdown_basis.measured == false
    end

    test "has no dollars per run where no run reported any, and no tickets for a run where fewer than three merged" do
      assert {:ok, model} = FleetModel.fit(observed(lone_runs(20, 10), reports_usd: false))

      assert model.usd_per_run == nil
      assert model.runs_per_ticket == nil
      assert model.cycle_days == nil
    end

    test "takes the dollars a run spent from the runs that reported any, and says how many that was" do
      reporting = lone_runs(10, 10)
      silent = lone_runs(10, 10, [usd: nil], 11)

      assert {:ok, model} = FleetModel.fit(observed(reporting ++ silent))

      # A run that reported nothing is not a run that cost nothing.
      assert_in_delta model.usd_per_run, 1.0, 1.0e-9
      assert model.usd_runs == 10
      assert model.runs == 20
    end

    test "measures how much longer a run takes beside others from runs that did share the machine" do
      # Runs alone take 10 minutes; runs two at a time take 20: each other run adds a tenth of what it takes alone... here, all of it.
      alone = lone_runs(10, 10)

      pairs =
        for i <- 1..10, side <- [0, 1] do
          start = DateTime.add(~U[2026-11-28 00:00:00.000000Z], i * 3 * 3600 + side, :second)

          %{
            id: Ecto.UUID.generate(),
            started_at: start,
            finished_at: DateTime.add(start, 1200, :second),
            state: "completed",
            usd: 1.0
          }
        end

      assert {:ok, model} = FleetModel.fit(observed(alone ++ pairs))

      assert model.slowdown_basis.measured
      assert_in_delta model.slowdown, 1.0, 0.05
      assert_in_delta model.base_seconds, 600, 30
    end
  end

  describe "the prediction" do
    defp model(over \\ []) do
      {:ok, fitted} = FleetModel.fit(observed(lone_runs(20, 60), delivered: []))
      Map.merge(fitted, Map.new(over))
    end

    test "with plenty of room, finishes what is queued, with a short wait and the cost of those runs" do
      # 20 runs of an hour in 14 days: 1.43 a day, 0.06 of a slot busy.
      predicted = FleetModel.predict(model(), 2, 1.5)

      assert predicted.stable
      assert_in_delta predicted.runs_per_day, 20 / 14, 1.0e-9
      assert_in_delta predicted.cost_per_day, 20 / 14 * 1.0, 1.0e-9
      assert predicted.mean_wait_seconds < 60
      assert predicted.capacity_per_day > 20
    end

    test "with more arriving than the slots can finish, finishes what they can, says the queue grows, and gives no wait" do
      # 48 runs a day of an hour need two slots busy all day; one slot finishes 24.
      busy = model(arrivals_per_day: 48.0)

      predicted = FleetModel.predict(busy, 1, 1.5)

      refute predicted.stable
      assert_in_delta predicted.runs_per_day, 24.0, 1.0e-6
      assert_in_delta predicted.backlog_growth_per_day, 24.0, 1.0e-6
      assert predicted.mean_wait_seconds == nil
    end

    test "a second slot gives twice the runs, until what arrives is finished" do
      busy = model(arrivals_per_day: 36.0)

      one = FleetModel.predict(busy, 1, 1.5)
      two = FleetModel.predict(busy, 2, 1.5)

      assert_in_delta two.runs_per_day, 36.0, 1.0e-6
      assert_in_delta one.runs_per_day, 24.0, 1.0e-6
      assert two.stable
      assert two.mean_wait_seconds > 0
    end

    test "waits longer as the slots fill, and longer again where run times are uneven" do
      even = model(arrivals_per_day: 20.0, cv2: 0.0)
      uneven = %{even | cv2: 4.0}

      light = FleetModel.predict(%{even | arrivals_per_day: 10.0}, 1, 1.5)
      heavy = FleetModel.predict(even, 1, 1.5)
      lumpy = FleetModel.predict(uneven, 1, 1.5)

      assert heavy.mean_wait_seconds > light.mean_wait_seconds
      assert lumpy.mean_wait_seconds > heavy.mean_wait_seconds
      # M/D/1 at a load of 20/24: the wait is half of M/M/1's, rho / (2 (1 - rho)) of a run.
      assert_in_delta heavy.mean_wait_seconds, 3600 * (20 / 24) / (2 * (1 - 20 / 24)), 1.0
    end

    test "runs take longer for each run beside them, so slots finish less than their number says" do
      slowed =
        model(
          arrivals_per_day: 200.0,
          slowdown: 0.5,
          slowdown_basis: %{measured: true, most: 4.0, why: "x"}
        )

      one = FleetModel.predict(slowed, 1, 1.5)
      four = FleetModel.predict(slowed, 4, 1.5)

      assert_in_delta one.runs_per_day, 24.0, 1.0e-6
      # Four at once each take 2.5 times as long: 4 x 24 / 2.5 runs a day, and not 96.
      assert_in_delta four.runs_per_day, 38.4, 1.0e-6
      refute four.extrapolated
      assert FleetModel.predict(slowed, 6, 1.5).extrapolated
    end

    test "the limit on open tickets caps what is let through, by how long a ticket stays open" do
      limited =
        model(
          arrivals_per_day: 100.0,
          cycle_days: 2.0,
          runs_per_ticket: 4.0,
          delivered_tickets: 5
        )

      predicted = FleetModel.predict(limited, 8, 1.5)

      # 12 open tickets, each open 2 days: 6 tickets a day, 24 runs a day, and 8 slots could do 192.
      assert predicted.limit == 12
      assert_in_delta predicted.runs_per_day, 24.0, 1.0e-6
      assert_in_delta predicted.tickets_per_day, 6.0, 1.0e-6
    end

    test "costs a ticket what its runs cost, and says nothing of it where the runs reported no dollars" do
      assert_in_delta FleetModel.predict(model(runs_per_ticket: 3.0), 2, 1.5).cost_per_ticket,
                      3.0,
                      1.0e-9

      silent = FleetModel.predict(model(usd_per_run: nil, runs_per_ticket: 3.0), 2, 1.5)
      assert silent.cost_per_day == nil
      assert silent.cost_per_ticket == nil
    end
  end

  describe "the constraint that binds" do
    defp constrained(over, slots) do
      fitted = model(over)
      {fitted, FleetModel.predict(fitted, slots, 1.5)}
    end

    test "is the slots when they finish less than arrives and the limit would let through, and the next is the one after" do
      {fitted, predicted} =
        constrained(
          [arrivals_per_day: 100.0, cycle_days: 0.1, runs_per_ticket: 4.0, delivered_tickets: 5],
          2
        )

      %{binds: binds, next: next, all: all} =
        FleetModel.constraints_for(fitted, predicted, 2, 1.5, nil)

      # 2 slots finish 48 runs a day, 100 arrive, and the limit of 3 open tickets lets through 120.
      assert binds == "slots"
      assert next == "demand"
      assert Enum.find(all, &(&1.name == "slots")).figure =~ "2 slots"
      assert Enum.find(all, &(&1.name == "failure rate")).figure =~ "of runs failed"
    end

    test "is the limit when the slots could finish more than it lets through, and demand when little is queued" do
      {fitted, predicted} =
        constrained(
          [arrivals_per_day: 100.0, cycle_days: 2.0, runs_per_ticket: 4.0, delivered_tickets: 5],
          8
        )

      assert FleetModel.constraints_for(fitted, predicted, 8, 1.5, nil).binds ==
               "open-ticket limit"

      {fitted, predicted} = constrained([], 8)
      assert FleetModel.constraints_for(fitted, predicted, 8, 1.5, nil).binds == "demand"
    end

    test "says the budget binds when a ticket costs more than the objective, and says what it costs" do
      {fitted, predicted} = constrained([runs_per_ticket: 3.0], 2)

      over = FleetModel.constraints_for(fitted, predicted, 2, 1.5, 2.0)
      assert over.budget_binds

      assert Enum.find(over.all, &(&1.name == "budget")).figure =~
               "$3.00 against an objective of $2.00"

      refute FleetModel.constraints_for(fitted, predicted, 2, 1.5, 5.0).budget_binds
    end

    test "says the limit is not known where too few tickets merged, and does not rank it" do
      {fitted, predicted} = constrained([], 2)

      %{all: all, binds: binds, next: next} =
        FleetModel.constraints_for(fitted, predicted, 2, 1.5, nil)

      limit = Enum.find(all, &(&1.name == "open-ticket limit"))
      assert limit.ceiling == nil
      assert limit.figure =~ "not known"
      assert binds in ["slots", "demand"] and next in ["slots", "demand"]
    end
  end

  describe "read from what was recorded" do
    defp run(ticket, days_before, minutes, state \\ "completed", over \\ []) do
      {:ok, created} =
        workload()
        |> put_in(["ticket", "number"], Integer.to_string(ticket))
        |> Map.put("id", Ecto.UUID.generate())
        |> Workloads.create()

      started = at(days_before)

      Repo.update_all(from(w in Workload, where: w.id == ^created.id),
        set:
          [
            state: state,
            started_at: started,
            finished_at: DateTime.add(started, minutes * 60, :second),
            inserted_at: DateTime.add(started, -(over[:queued_minutes] || 0) * 60, :second),
            claimed_at: started
          ] ++ Keyword.take(over, [:record])
      )

      created.id
    end

    defp spent(id, ticket, usd, occurred_at) do
      Repo.insert!(%SpendEntry{
        workload_id: id,
        step: 0,
        kind: "implementation",
        unit: "usd",
        source: "reported",
        amount: usd,
        repository: "erinversfeldcodes/gazebolang",
        ticket_number: ticket,
        occurred_at: occurred_at,
        recorded_at: @to
      })
    end

    test "observing reads the runs that ended in the window, what each spent, and how many were queued" do
      for n <- 1..4 do
        id = run(n, 3, 10)
        spent(id, n, 2.0, at(3))
      end

      run(9, 3, 10, "running", [])
      Repo.update_all(from(w in Workload, where: w.ticket_number == 9), set: [finished_at: nil])
      # Outside the window.
      run(10, 40, 10)

      observed = FleetModel.observe(at(14), @to)

      assert length(observed.runs) == 4
      assert Enum.all?(observed.runs, &(&1.usd == 2.0))

      # A run with no ledger rows spent nothing that was reported, which is not the same as $0.
      silent = run(11, 3, 10)
      assert [%{usd: nil}] = Enum.filter(FleetModel.observe(at(14), @to).runs, &(&1.id == silent))
      assert observed.arrivals == 5
      assert observed.reports_usd
      assert_in_delta observed.days, 14.0, 1.0e-9
    end

    test "observing reads how long a ticket was open before its pull request merged" do
      id =
        run(1, 6, 10, "completed", record: %{"pullRequest" => %{"number" => "11", "url" => "u"}})

      assert id

      Repo.insert!(%PullRequest{
        repository: "erinversfeldcodes/gazebolang",
        number: 11,
        url: "u",
        state: "merged",
        checks: "passing",
        changed_at: at(5),
        refreshed_at: @to
      })

      assert [%{approved: approved, merged_at: merged}] =
               FleetModel.observe(at(14), @to).delivered

      assert DateTime.diff(merged, approved, :hour) == 24
    end
  end

  describe "the back-test" do
    # Twenty-one days of a steady load before the cut and a week after it: a run an hour long every
    # three hours, which is what the model should predict for the week that follows.
    defp steady(from_days_before, to_days_before, minutes \\ 60) do
      start = at(from_days_before)
      count = round((from_days_before - to_days_before) * 8)

      for i <- 0..(count - 1) do
        id = run(100 + i + round(from_days_before * 1000), from_days_before, minutes)

        started = DateTime.add(start, i * 3 * 3600, :second)

        Repo.update_all(from(w in Workload, where: w.id == ^id),
          set: [
            started_at: started,
            finished_at: DateTime.add(started, minutes * 60, :second),
            inserted_at: started,
            claimed_at: started
          ]
        )

        spent(id, i, 1.5, started)
      end
    end

    test "sets the prediction made at an earlier time beside what happened after it, and shows the error" do
      steady(35, 0)

      %{cuts: [recent, earlier], mean_abs_error: error} = FleetModel.backtest(@to, 1.5)

      assert recent.refused == nil
      assert recent.predicted.runs_per_day > 0
      assert_in_delta recent.actual.runs_per_day, 8.0, 0.5
      # A steady load is predicted close to what then happened.
      assert abs(recent.errors.runs_per_day.error) < 0.1
      assert abs(recent.errors.cost_per_day.error) < 0.1
      assert earlier.refused == nil
      assert error != nil and error < 0.25
    end

    test "says a cut could not be predicted, and why, where the records before it were too few" do
      steady(8, 0)

      %{cuts: [recent, earlier], mean_abs_error: error} = FleetModel.backtest(@to, 1.5)

      assert recent.refused.sample < 20
      assert recent.predicted == nil
      assert earlier.refused != nil
      assert error == nil
    end

    test "is wrong by as much as it is, and says so: a load that changed after the cut is not predicted" do
      steady(35, 7)
      # In the last week the runs came four times as often.
      for i <- 0..167 do
        id = run(5000 + i, 7, 60)
        started = DateTime.add(at(7), i * 3600, :second)

        Repo.update_all(from(w in Workload, where: w.id == ^id),
          set: [
            started_at: started,
            finished_at: DateTime.add(started, 3600, :second),
            inserted_at: started,
            claimed_at: started
          ]
        )
      end

      %{cuts: [recent | _]} = FleetModel.backtest(@to, 1.5)

      assert recent.errors.runs_per_day.error < -0.3
    end
  end
end
