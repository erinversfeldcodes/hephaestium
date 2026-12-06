defmodule ControlPlane.FleetModel do
  @moduledoc """
  What a number of slots and a limit on open tickets would do: how many runs and tickets they
  finish in a day, what that costs, and how long a run waits to be given, predicted from what the
  control plane recorded of its own runs, and checked against what then happened.

  The model is a queue with `slots` servers, small enough to be read and argued with. Runs arrive
  at the rate they were queued at. A run takes the time the recorded runs took, and takes longer
  the more runs share the machine, by the amount the recorded runs show (a straight line through
  their durations against how many ran with them), or not at all where the records show no such
  thing. The wait is the Erlang C wait of a queue with that many servers, scaled by how uneven
  the recorded durations are (Allen and Cunneen). The limit on open tickets caps the tickets in
  the system by Little's law: tickets finished a day cannot exceed the limit divided by how long
  a ticket stays open. Cost is the dollars a recorded run spent, on average, for each run.

  It says where it does not know. With fewer than twenty recorded runs it predicts nothing and says
  how many it had. A figure it has no record for (the dollars of a run when none reported any, taken from the runs that did and said how many,
  the tickets delivered when fewer than three were) is nil, never a guess. The back-test makes the
  prediction as of an earlier time, from only what was recorded before it, and sets it beside
  what happened after, so that the error is a measured one.
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{PullRequest, Repo, SlotIdle, SpendEntry, Workload}

  @day 86_400

  # How much recorded history a figure needs before it is said.
  @min_runs 20
  @min_tickets 3

  # The days of records the prediction is made from, and the days the back-test lets pass to see
  # what happened.
  @window_days 14
  @horizon_days 7

  @doc "How many recorded runs a prediction needs."
  @spec min_runs() :: pos_integer()
  def min_runs, do: @min_runs

  @doc "The days of records a prediction reads."
  @spec window_days() :: pos_integer()
  def window_days, do: @window_days

  @doc "The days the back-test lets pass before it looks at what happened."
  @spec horizon_days() :: pos_integer()
  def horizon_days, do: @horizon_days

  # ---- the report

  @doc """
  The prediction for `slots` as of `to`, with the open-ticket limit `multiplier` times the
  slots, the constraint that binds, and the back-test of the model. `objective_usd` is the
  dollars a delivered ticket may cost, which the budget constraint is measured against.
  """
  @spec report(DateTime.t(), pos_integer(), number(), number() | nil) :: map()
  def report(%DateTime{} = to, slots, multiplier, objective_usd \\ nil) do
    observed = observe(DateTime.add(to, -@window_days * @day, :second), to)

    base = %{
      to: to,
      slots: slots,
      limit: open_limit(slots, multiplier),
      window_days: @window_days,
      horizon_days: @horizon_days,
      min_runs: @min_runs,
      observed: summary(observed),
      backtest: backtest(to, multiplier)
    }

    case fit(observed) do
      {:ok, model} ->
        predicted = predict(model, slots, multiplier)

        Map.merge(base, %{
          prediction: predicted,
          refused: nil,
          model: model_facts(model),
          constraints: constraints_for(model, predicted, slots, multiplier, objective_usd)
        })

      {:refused, reason} ->
        Map.merge(base, %{prediction: nil, refused: reason, model: nil, constraints: nil})
    end
  end

  @doc "How many tickets may be open with this many slots."
  @spec open_limit(pos_integer(), number()) :: pos_integer()
  def open_limit(slots, multiplier), do: ceil(multiplier * slots)

  # ---- what was recorded

  @doc """
  What was recorded over `[from, to)`: the runs that started in it and have ended, how many were
  queued in it, the tickets that merged in it and how long each took from approval, the dollars
  spent in it, and how long the slots stood idle.
  """
  @spec observe(DateTime.t(), DateTime.t()) :: map()
  def observe(from, to) do
    days = DateTime.diff(to, from, :second) / @day

    runs =
      Repo.all(
        from w in Workload,
          where: not is_nil(w.started_at) and w.started_at >= ^from and w.started_at < ^to,
          where: not is_nil(w.finished_at),
          select: %{
            id: w.id,
            started_at: w.started_at,
            finished_at: w.finished_at,
            state: w.state
          }
      )

    spent =
      Repo.all(
        from e in SpendEntry,
          where: e.workload_id in subquery(started_in(from, to)) and e.unit == "usd",
          group_by: e.workload_id,
          select: {e.workload_id, sum(e.amount)}
      )
      |> Map.new()

    %{
      from: from,
      to: to,
      days: days,
      runs: Enum.map(runs, &Map.put(&1, :usd, Map.get(spent, &1.id))),
      arrivals:
        Repo.aggregate(
          from(w in Workload, where: w.inserted_at >= ^from and w.inserted_at < ^to),
          :count
        ),
      delivered: delivered(from, to),
      reports_usd: spent != %{},
      idle_seconds:
        Repo.aggregate(
          from(i in SlotIdle,
            where: i.day >= ^DateTime.to_date(from) and i.day < ^DateTime.to_date(to)
          ),
          :sum,
          :seconds
        ) || 0
    }
  end

  defp started_in(from, to),
    do:
      from(w in Workload,
        where: not is_nil(w.started_at) and w.started_at >= ^from and w.started_at < ^to,
        select: w.id
      )

  # The tickets whose pull request merged in the window, with how long each had been open: from
  # the first run of the ticket that made a change to the merge.
  defp delivered(from, to) do
    first =
      from w in Workload,
        where: change_run?(w.workload) and not revision?(w.workload),
        group_by: [w.repository, w.ticket_number],
        select: %{
          repository: w.repository,
          ticket: w.ticket_number,
          approved: min(w.inserted_at),
          pr:
            max(
              fragment(
                "CASE WHEN ?->'pullRequest'->>'number' ~ '^[0-9]+$' THEN (?->'pullRequest'->>'number')::bigint END",
                w.record,
                w.record
              )
            )
        }

    Repo.all(
      from t in subquery(first),
        join: p in PullRequest,
        on: p.repository == t.repository and p.number == t.pr,
        where: p.state == "merged" and p.changed_at >= ^from and p.changed_at < ^to,
        select: %{approved: t.approved, merged_at: p.changed_at}
    )
  end

  defp summary(%{runs: runs} = observed) do
    %{
      days: observed.days,
      runs: length(runs),
      arrivals: observed.arrivals,
      delivered_tickets: length(observed.delivered)
    }
  end

  # ---- the fit

  @doc """
  The model that the observations fit, or `{:refused, reason}` that says how little there was.
  """
  @spec fit(map()) :: {:ok, map()} | {:refused, map()}
  def fit(%{runs: runs} = observed) when length(runs) < @min_runs do
    {:refused,
     %{
       reason:
         "#{length(runs)} #{plural(length(runs), "run")} ended in the #{round(observed.days)} days read, and at least #{@min_runs} are needed to predict anything",
       sample: length(runs),
       needed: @min_runs
     }}
  end

  def fit(%{runs: runs} = observed) do
    seconds = Enum.map(runs, &DateTime.diff(&1.finished_at, &1.started_at, :second))
    n = length(runs)
    mean = Enum.sum(seconds) / n
    variance = Enum.sum(for s <- seconds, do: (s - mean) * (s - mean)) / n

    {base, slowdown, shared} = slowdown(runs, seconds, mean)
    failed = for {r, s} <- Enum.zip(runs, seconds), r.state in ["failed", "timed_out"], do: s
    busy = Enum.sum(seconds)

    delivered = observed.delivered
    tickets = length(delivered)

    cycles =
      for t <- delivered, do: max(DateTime.diff(t.merged_at, t.approved, :second), 0) / @day

    {:ok,
     %{
       days: observed.days,
       runs: n,
       arrivals_per_day: observed.arrivals / observed.days,
       base_seconds: base,
       mean_seconds: mean,
       slowdown: slowdown,
       slowdown_basis: shared,
       cv2: if(mean > 0, do: variance / (mean * mean), else: 0.0),
       failure_share: n_failed(runs) / n,
       wasted_share: if(busy > 0, do: Enum.sum(failed) / busy, else: 0.0),
       usd_per_run: usd_per_run(runs, observed.reports_usd),
       usd_runs: Enum.count(runs, & &1.usd),
       runs_per_ticket: if(tickets >= @min_tickets, do: n / tickets, else: nil),
       cycle_days: if(tickets >= @min_tickets, do: Enum.sum(cycles) / tickets, else: nil),
       delivered_tickets: tickets,
       busy_slots: busy / (observed.days * @day),
       idle_seconds: observed.idle_seconds
     }}
  end

  # The dollars a run spent, from the runs that reported any: a run with no ledger row is a run
  # whose cost is not known, and counting it as nothing would understate what a run costs.
  defp usd_per_run(runs, true) do
    reported = for %{usd: usd} when is_number(usd) <- runs, do: usd
    if reported == [], do: nil, else: Enum.sum(reported) / length(reported)
  end

  defp usd_per_run(_runs, _reports_usd), do: nil

  defp n_failed(runs), do: Enum.count(runs, &(&1.state in ["failed", "timed_out"]))

  # How much longer a run takes for each other run sharing the machine, as a share of what it takes
  # alone: the slope of duration on the mean number of runs at once during it, over its intercept.
  # Said only where the records show runs at more than one level of sharing.
  defp slowdown(runs, seconds, mean) do
    levels = concurrency(runs)
    points = Enum.zip(levels, seconds)
    {low, high} = Enum.min_max(levels)

    if high - low < 0.5 do
      {mean, 0.0,
       %{
         measured: false,
         most: high,
         why:
           "the recorded runs never shared the machine by more than #{Float.round(high - low, 1)} of a run on average, so the cost of sharing is not in them"
       }}
    else
      {slope, intercept} = line(points)
      alone = intercept + slope
      # No slowdown, or a line that says a run takes no time alone, is a run taking what it took.
      base = if slope > 0 and alone > 0, do: alone, else: mean

      k = if slope > 0 and alone > 0, do: slope / alone, else: 0.0

      {max(base, 1.0), k,
       %{
         measured: true,
         most: high,
         why:
           if(k > 0,
             do:
               "runs took #{Float.round(k * 100, 1)}% longer for each other run beside them, from runs shared with up to #{Float.round(high, 1)} at once",
             else:
               "runs took no longer when more shared the machine, up to #{Float.round(high, 1)} at once"
           )
       }}
    end
  end

  # Least squares of duration on (concurrency), as {slope, intercept at concurrency 0}.
  defp line(points) do
    n = length(points)
    {sx, sy} = Enum.reduce(points, {0.0, 0.0}, fn {x, y}, {a, b} -> {a + x, b + y} end)
    mx = sx / n
    my = sy / n
    sxx = Enum.sum(for {x, _} <- points, do: (x - mx) * (x - mx))
    sxy = Enum.sum(for {x, y} <- points, do: (x - mx) * (y - my))

    if sxx == 0 do
      {0.0, my}
    else
      slope = sxy / sxx
      {slope, my - slope * mx}
    end
  end

  # For each run, how many runs were under way on average while it ran (itself counted).
  defp concurrency(runs) do
    steps =
      runs
      |> Enum.flat_map(fn r ->
        [
          {DateTime.to_unix(r.started_at, :microsecond), 1},
          {DateTime.to_unix(r.finished_at, :microsecond), -1}
        ]
      end)
      |> Enum.sort()

    # The running total of run-seconds at each moment a run starts or ends.
    {totals, _, _, _} =
      Enum.reduce(steps, {%{}, 0, 0, nil}, fn {at, change}, {map, now, area, last} ->
        area = if last, do: area + now * (at - last), else: area
        {Map.put(map, at, area), now + change, area, at}
      end)

    for r <- runs do
      s = DateTime.to_unix(r.started_at, :microsecond)
      e = DateTime.to_unix(r.finished_at, :microsecond)
      if e > s, do: (totals[e] - totals[s]) / (e - s), else: 1.0
    end
  end

  defp model_facts(model) do
    Map.take(model, [
      :runs,
      :arrivals_per_day,
      :base_seconds,
      :mean_seconds,
      :slowdown,
      :slowdown_basis,
      :cv2,
      :failure_share,
      :wasted_share,
      :usd_per_run,
      :usd_runs,
      :runs_per_ticket,
      :cycle_days,
      :delivered_tickets,
      :busy_slots,
      :idle_seconds
    ])
  end

  # ---- the prediction

  @doc """
  What `slots` slots with the open-ticket limit `multiplier * slots` would do, from the model.
  """
  @spec predict(map(), pos_integer(), number()) :: map()
  def predict(model, slots, multiplier) do
    lambda = model.arrivals_per_day

    # The most runs a day that the open-ticket limit lets through: tickets open at once over how
    # long one stays open, times the runs a ticket takes. Unknown with too few tickets.
    limit_runs =
      if model.cycle_days && model.cycle_days > 0 && model.runs_per_ticket,
        do: open_limit(slots, multiplier) / model.cycle_days * model.runs_per_ticket

    admitted = Enum.min([lambda] ++ List.wrap(limit_runs))
    {busy, seconds} = settle(model, slots, admitted)
    capacity = slots * @day / stretched(model, slots)
    stable = admitted < capacity * 0.999

    runs_per_day = min(admitted, capacity)
    offered = admitted * seconds / @day

    %{
      slots: slots,
      limit: open_limit(slots, multiplier),
      arrivals_per_day: lambda,
      admitted_per_day: admitted,
      capacity_per_day: capacity,
      runs_per_day: runs_per_day,
      busy_slots: busy,
      run_seconds: seconds,
      utilisation: min(offered / slots, 1.0),
      stable: stable,
      backlog_growth_per_day: if(stable, do: 0.0, else: admitted - capacity),
      mean_wait_seconds: if(stable, do: wait(slots, offered, seconds, model.cv2)),
      cost_per_day: model.usd_per_run && runs_per_day * model.usd_per_run,
      tickets_per_day: model.runs_per_ticket && runs_per_day / model.runs_per_ticket,
      cost_per_ticket:
        model.usd_per_run && model.runs_per_ticket && model.usd_per_run * model.runs_per_ticket,
      extrapolated: slots > max(1.0, model.slowdown_basis.most) * 1.0 and model.slowdown > 0
    }
  end

  # How long a run takes when `busy` slots are in use: its time alone, stretched for each other.
  defp stretched(model, busy), do: model.base_seconds * (1 + model.slowdown * (busy - 1))

  # The number of slots in use and the time a run takes at it: a run takes longer the more are in
  # use, and more are in use the longer runs take, so this is walked to where they agree.
  defp settle(model, slots, admitted) do
    Enum.reduce_while(1..50, {1.0, stretched(model, 1.0)}, fn _, {busy, seconds} ->
      busy_now = min(slots * 1.0, max(admitted * seconds / @day, 1.0))
      seconds_now = stretched(model, busy_now)

      if abs(busy_now - busy) < 1.0e-6,
        do: {:halt, {busy_now, seconds_now}},
        else: {:cont, {busy_now, seconds_now}}
    end)
  end

  # The mean seconds a run waits for a slot: the Erlang C wait of a queue with `slots` servers and
  # `offered` runs' worth of work, scaled by (1 + cv2) / 2 for how uneven the run times are.
  defp wait(slots, offered, seconds, cv2) do
    utilisation = offered / slots

    cond do
      offered <= 0 ->
        0.0

      utilisation >= 1 ->
        nil

      true ->
        blocking = Enum.reduce(1..slots, 1.0, fn k, b -> offered * b / (k + offered * b) end)
        chance = blocking / (1 - utilisation * (1 - blocking))
        chance * seconds / (slots - offered) * (1 + cv2) / 2
    end
  end

  # ---- the constraints

  @doc """
  What stops more being done, for this prediction: the ceilings on runs a day that the slots, the
  limit on open tickets and what arrives each set (the smallest is what binds now and the next
  smallest is what binds after it is relaxed), and the failure rate and the budget, which are
  not ceilings but say what they cost, each with the figure behind it.
  """
  @spec constraints_for(map(), map(), pos_integer(), number(), number() | nil) :: map()
  def constraints_for(model, predicted, slots, multiplier, objective_usd) do
    ceilings =
      [
        %{
          name: "slots",
          ceiling: predicted.capacity_per_day,
          figure:
            "#{slots} #{plural(slots, "slot")} at #{round(stretched(model, slots))} seconds a run (#{round(model.base_seconds)} alone, stretched for sharing) finish at most #{Float.round(predicted.capacity_per_day, 1)} runs a day"
        },
        %{
          name: "open-ticket limit",
          ceiling:
            if(model.cycle_days && model.cycle_days > 0 && model.runs_per_ticket,
              do: open_limit(slots, multiplier) / model.cycle_days * model.runs_per_ticket
            ),
          figure:
            if(model.cycle_days && model.runs_per_ticket,
              do:
                "#{open_limit(slots, multiplier)} open tickets, each open #{Float.round(model.cycle_days, 1)} days on average, at #{Float.round(model.runs_per_ticket, 1)} runs a ticket let through at most #{Float.round(open_limit(slots, multiplier) / max(model.cycle_days, 1.0e-9) * model.runs_per_ticket, 1)} runs a day",
              else:
                "not known: #{model.delivered_tickets} #{plural(model.delivered_tickets, "ticket")} merged in the window and at least #{@min_tickets} are needed"
            )
        },
        %{
          name: "demand",
          ceiling: model.arrivals_per_day,
          figure:
            "runs were queued at #{Float.round(model.arrivals_per_day, 1)} a day, so more slots cannot finish more than that unless more work is approved"
        }
      ]

    known = Enum.filter(ceilings, & &1.ceiling)
    [first, second | _] = Enum.sort_by(known, & &1.ceiling) ++ [nil, nil]

    levers = [
      %{
        name: "failure rate",
        ceiling: nil,
        figure:
          "#{percent(model.failure_share)} of runs failed or timed out, and #{percent(model.wasted_share)} of worker time went on them; with none the slots would finish #{Float.round(predicted.capacity_per_day / max(1 - model.wasted_share, 0.01), 1)} runs a day, not #{Float.round(predicted.capacity_per_day, 1)}"
      },
      %{
        name: "budget",
        ceiling: nil,
        figure: budget(predicted, objective_usd)
      }
    ]

    %{
      all: ceilings ++ levers,
      binds: first && first.name,
      next: second && second.name,
      budget_binds:
        objective_usd != nil and predicted.cost_per_ticket != nil and
          predicted.cost_per_ticket > objective_usd
    }
  end

  defp budget(%{cost_per_ticket: nil}, _),
    do:
      "not known: no run reported dollars, or too few tickets merged to say what one ticket costs"

  defp budget(%{cost_per_ticket: cost}, nil),
    do: "a ticket costs $#{money(cost)}; no objective is set to measure that against"

  defp budget(%{cost_per_ticket: cost}, objective) when cost > objective,
    do:
      "a ticket costs $#{money(cost)} against an objective of $#{money(objective)}: the budget binds before the slots do"

  defp budget(%{cost_per_ticket: cost}, objective),
    do: "a ticket costs $#{money(cost)} against an objective of $#{money(objective)}: within it"

  defp money(value), do: :erlang.float_to_binary(value * 1.0, decimals: 2)
  defp percent(share), do: "#{Float.round(share * 100, 1)}%"
  defp plural(1, noun), do: noun
  defp plural(_, noun), do: noun <> "s"

  # ---- the back-test

  @doc """
  The prediction made as of each of two earlier moments, from only what was recorded in the
  window before it, set beside what happened in the horizon after it. The slots it predicts for are
  the most runs that were seen at once after the moment: the control plane keeps no history of how
  many slots were connected, and a run seen only as many at once as ran. Each figure carries what
  was predicted, what happened, and the error between them as a share of what happened.
  """
  @spec backtest(DateTime.t(), number()) :: map()
  def backtest(to, multiplier) do
    cuts =
      for back <- [1, 2] do
        cut = DateTime.add(to, -back * @horizon_days * @day, :second)
        test_at(cut, multiplier)
      end

    measured =
      for %{errors: errors} <- cuts,
          errors != nil,
          {_, %{error: error}} <- errors,
          error != nil,
          do: abs(error)

    %{
      cuts: cuts,
      mean_abs_error: if(measured == [], do: nil, else: Enum.sum(measured) / length(measured)),
      measured: length(measured)
    }
  end

  defp test_at(cut, multiplier) do
    after_to = DateTime.add(cut, @horizon_days * @day, :second)
    seen = observe(cut, after_to)
    trained = observe(DateTime.add(cut, -@window_days * @day, :second), cut)
    slots = max(most_at_once(seen.runs), 1)

    case fit(trained) do
      {:refused, reason} ->
        %{
          cut: cut,
          ends: after_to,
          refused: reason,
          slots: slots,
          predicted: nil,
          actual: nil,
          errors: nil
        }

      {:ok, model} ->
        predicted = predict(model, slots, multiplier)
        actual = happened(seen, cut, after_to)

        %{
          cut: cut,
          ends: after_to,
          refused: nil,
          slots: slots,
          predicted:
            Map.take(predicted, [
              :runs_per_day,
              :cost_per_day,
              :tickets_per_day,
              :mean_wait_seconds
            ]),
          actual: actual,
          errors: %{
            runs_per_day: error(predicted.runs_per_day, actual.runs_per_day),
            cost_per_day: error(predicted.cost_per_day, actual.cost_per_day),
            tickets_per_day: error(predicted.tickets_per_day, actual.tickets_per_day),
            mean_wait_seconds: error(predicted.mean_wait_seconds, actual.mean_wait_seconds)
          }
        }
    end
  end

  defp error(predicted, actual) when is_number(predicted) and is_number(actual) and actual > 0,
    do: %{predicted: predicted, actual: actual, error: (predicted - actual) / actual}

  defp error(predicted, actual), do: %{predicted: predicted, actual: actual, error: nil}

  # What happened in the horizon: runs that ended a day, the dollars spent a day, tickets merged a
  # day, and the mean seconds the runs given in it waited.
  defp happened(seen, from, to) do
    days = seen.days

    spent =
      Repo.one(
        from e in SpendEntry,
          where: e.unit == "usd" and e.occurred_at >= ^from and e.occurred_at < ^to,
          select: sum(e.amount)
      )

    waits =
      Repo.all(
        from w in Workload,
          where: not is_nil(w.claimed_at) and w.claimed_at >= ^from and w.claimed_at < ^to,
          select: {w.inserted_at, w.claimed_at}
      )
      |> Enum.map(fn {queued, claimed} ->
        max(DateTime.diff(claimed, queued, :microsecond) / 1.0e6, 0.0)
      end)

    %{
      runs_per_day: length(seen.runs) / days,
      cost_per_day: if(spent, do: spent / days),
      tickets_per_day: length(seen.delivered) / days,
      mean_wait_seconds: if(waits != [], do: Enum.sum(waits) / length(waits)),
      sample: %{runs: length(seen.runs), tickets: length(seen.delivered), waits: length(waits)}
    }
  end

  defp most_at_once(runs) do
    runs
    |> Enum.flat_map(fn r ->
      [
        {DateTime.to_unix(r.started_at, :microsecond), 1},
        {DateTime.to_unix(r.finished_at, :microsecond), -1}
      ]
    end)
    |> Enum.sort()
    |> Enum.reduce({0, 0}, fn {_, change}, {now, most} ->
      {now + change, max(now + change, most)}
    end)
    |> elem(1)
  end
end
