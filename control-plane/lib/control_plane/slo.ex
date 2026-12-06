defmodule ControlPlane.Slo do
  @moduledoc """
  What working means for runs and delivery, said as five indicators over a window of days, each
  with an objective and the budget the objective leaves.

  Each indicator is read from what the control plane kept and from nothing else. A **budget** is
  the amount of the bad thing the objective allows over the window: the runs that may fail, the
  worker time that may be wasted, the minutes the control plane may be gone, the dollars that may
  be spent. It is **burnt** once the bad thing has used more than that. With fewer than
  five events behind an indicator, or no way to measure it yet, the indicator is **unknown** and
  says why: it never shows a figure it cannot stand behind.

  The window is a stated stretch ending at a stated moment, and the report is a pure reading of
  the records over it, so the same records give the same report.
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{LivenessBeat, PullRequest, Repo, Soak, SpendEntry, Workload}

  # Fewer events than this say nothing: one failure in three runs is not a rate.
  @min_sample 5

  # Chosen and not measured. Each is a setting, `HEPH_SLO_OBJECTIVES`, and the record that states
  # them says why these values.
  @defaults %{
    window_days: 28,
    delivery: 0.8,
    merge: 0.8,
    merge_hours: 24,
    waste: 0.35,
    availability: 0.99,
    spend_usd: 10.0
  }

  # A day is the least that says anything about availability.
  @watched_for 86_400

  # The states in which a run that makes a change has ended for a reason of the work.
  @change_ended ~w(completed failed timed_out pushed)

  # The number of the pull request a run's record names, which is a string of digits where there
  # is one.
  defmacrop pr_number(record) do
    quote do
      fragment(
        "CASE WHEN ?->'pullRequest'->>'number' ~ '^[0-9]+$' THEN (?->'pullRequest'->>'number')::bigint END",
        unquote(record),
        unquote(record)
      )
    end
  end

  @doc "The objectives in force: the defaults, and what `HEPH_SLO_OBJECTIVES` sets."
  @spec objectives() :: map()
  def objectives, do: Map.merge(@defaults, configured())

  @doc "The objectives that apply when nothing is set."
  @spec defaults() :: map()
  def defaults, do: @defaults

  @doc "How many events an indicator needs before it says anything."
  @spec min_sample() :: pos_integer()
  def min_sample, do: @min_sample

  @doc "The repository a burnt budget is told in, or nil: nothing is raised."
  @spec notice_repository() :: String.t() | nil
  def notice_repository, do: (Application.get_env(:control_plane, :slo) || [])[:notice_repository]

  @doc """
  Read `key=value,key=value` as objectives. A key not named above, a value out of its range,
  or one that is not a number is an error that says which.
  """
  @spec parse(String.t()) :: {:ok, map()} | {:error, String.t()}
  def parse(text) when is_binary(text) do
    text
    |> String.split(",", trim: true)
    |> Enum.map(&String.trim/1)
    |> Enum.reject(&(&1 == ""))
    |> Enum.reduce_while({:ok, %{}}, fn pair, {:ok, found} ->
      case objective(pair) do
        {:ok, key, value} -> {:cont, {:ok, Map.put(found, key, value)}}
        {:error, message} -> {:halt, {:error, message}}
      end
    end)
  end

  @ranges %{
    window_days: {:integer, 1, 90},
    delivery: {:share, 0.5, 0.999},
    merge: {:share, 0.5, 0.999},
    merge_hours: {:integer, 1, 720},
    waste: {:share, 0.01, 0.9},
    availability: {:share, 0.5, 0.99999},
    spend_usd: {:amount, 0.01, 100_000.0}
  }

  defp objective(pair) do
    with [name, text] <- String.split(pair, "=", parts: 2),
         key when not is_nil(key) <- Enum.find(Map.keys(@ranges), &(Atom.to_string(&1) == name)),
         {kind, low, high} = Map.fetch!(@ranges, key),
         {:ok, value} <- number(kind, String.trim(text)),
         true <- value >= low and value <= high do
      {:ok, key, value}
    else
      _ -> {:error, "#{inspect(pair)} is not one of: #{explain()}"}
    end
  end

  defp number(:integer, text) do
    case Integer.parse(text) do
      {value, ""} -> {:ok, value}
      _ -> :error
    end
  end

  defp number(_, text) do
    case Float.parse(text) do
      {value, ""} -> {:ok, value}
      _ -> :error
    end
  end

  defp explain do
    @ranges
    |> Enum.sort()
    |> Enum.map_join(", ", fn {key, {_, low, high}} -> "#{key} (#{low} to #{high})" end)
  end

  @doc "Raise at the start when the setting is not readable, naming it."
  @spec check!() :: :ok
  def check! do
    case configured_text() do
      nil ->
        :ok

      text ->
        case parse(text) do
          {:ok, _} -> :ok
          {:error, message} -> raise "HEPH_SLO_OBJECTIVES #{message}"
        end
    end
  end

  defp configured_text, do: (Application.get_env(:control_plane, :slo) || [])[:objectives]

  defp configured do
    with text when is_binary(text) <- configured_text(), {:ok, found} <- parse(text) do
      found
    else
      _ -> %{}
    end
  end

  @doc """
  The five indicators over the window `[from, to)`, under these objectives (the ones in force,
  changed by any given).
  """
  @spec report(DateTime.t(), DateTime.t(), map()) :: map()
  def report(%DateTime{} = from, %DateTime{} = to, given \\ %{}) do
    objectives = Map.merge(objectives(), given)

    %{
      from: from,
      to: to,
      window_days: div(DateTime.diff(to, from, :second), 86_400),
      min_sample: @min_sample,
      indicators: [
        delivery(from, to, objectives),
        merge(from, to, objectives),
        waste(from, to, objectives),
        availability(from, to, objectives),
        spend(from, to, objectives)
      ]
    }
  end

  @doc "The indicators of the report whose budget is burnt."
  @spec burnt(map()) :: [map()]
  def burnt(%{indicators: indicators}), do: Enum.filter(indicators, &(&1.status == "burnt"))

  # An indicator in the shape every one has. With a reason it is unknown; otherwise `allowed` and
  # `used` are its budget, in `unit`, and it is burnt once more was used than was allowed.
  defp indicator(key, name, measures, objective, cannot_know, attrs) do
    base = %{
      key: key,
      name: name,
      measures: measures,
      objective: objective,
      cannot_know: cannot_know,
      sample: attrs.sample,
      sample_unit: attrs.sample_unit,
      look_at: Map.get(attrs, :look_at, []),
      tickets: Map.get(attrs, :tickets, [])
    }

    extra = Map.get(attrs, :extra, %{})

    case attrs do
      %{unknown: reason} when is_binary(reason) ->
        base
        |> Map.merge(%{status: "unknown", unknown: reason, value: nil, budget: nil})
        |> Map.merge(extra)

      %{value: value, allowed: allowed, used: used, unit: unit} ->
        allowed = Float.round(allowed * 1.0, 6)

        base
        |> Map.merge(%{
          status: if(used > allowed, do: "burnt", else: "ok"),
          unknown: nil,
          value: value,
          budget: %{
            allowed: allowed,
            used: used,
            remaining: Float.round(allowed - used, 6),
            remaining_share: remaining_share(allowed, used),
            unit: unit
          }
        })
        |> Map.merge(extra)
    end
  end

  defp remaining_share(allowed, used) when allowed > 0,
    do: Float.round((allowed - used) / allowed, 6)

  defp remaining_share(_allowed, used), do: if(used > 0, do: -1.0, else: 1.0)

  defp too_few(count, noun),
    do: "#{count} #{noun} in the window, and at least #{@min_sample} are needed to say"

  # ---- the share of runs that deliver

  defp delivery(from, to, objectives) do
    runs = ended_runs(from, to, changes_only: true)
    sample = length(runs)
    bad = Enum.reject(runs, &(&1.state == "completed"))

    attrs =
      if sample < @min_sample do
        %{unknown: too_few(sample, "runs that make a change ended")}
      else
        %{
          value: (sample - length(bad)) / sample,
          allowed: (1 - objectives.delivery) * sample,
          used: length(bad),
          unit: "runs",
          look_at: delivery_look_at(bad),
          tickets: worst_tickets(bad, &"#{&1} runs did not deliver")
        }
      end

    indicator(
      "delivery",
      "Runs delivering",
      "The share of runs that make a change (an implementation or a revision) and end for a reason of the work that end completed, not failed, timed out or pushed a branch with no pull request.",
      "At least #{percent(objectives.delivery)} of those runs deliver.",
      "A run that completed is counted as delivering though its change may later be rejected; whether it was merged is the merge indicator. A run a person cancelled, or the usage limit stopped, says nothing of the work and is left out.",
      Map.merge(%{sample: sample, sample_unit: "runs"}, attrs)
    )
  end

  defp delivery_look_at(bad) do
    for {state, runs} <- Enum.group_by(bad, & &1.state) |> Enum.sort_by(&(-length(elem(&1, 1)))) do
      "#{length(runs)} #{plural(length(runs), "run")} #{ending(state)}"
    end
  end

  defp ending("timed_out"), do: "timed out"
  defp ending("failed"), do: "failed"
  defp ending("pushed"), do: "pushed a branch and opened no pull request"
  defp ending(other), do: "ended #{other}"

  defp plural(1, noun), do: noun
  defp plural(_, noun), do: noun <> "s"

  # The tickets with the most of these runs, at most three.
  defp worst_tickets(runs, why) do
    runs
    |> Enum.group_by(&{&1.repository, &1.ticket_number})
    |> Enum.map(fn {{repository, number}, group} ->
      %{repository: repository, number: number, why: why.(length(group)), count: length(group)}
    end)
    |> Enum.sort_by(&{-&1.count, &1.repository, &1.number})
    |> Enum.take(3)
    |> Enum.map(&Map.delete(&1, :count))
  end

  # ---- the time from approval to merge

  defp merge(from, to, objectives) do
    limit = objectives.merge_hours * 3600

    judged =
      for t <- approved_tickets(from, to), reduce: [] do
        found ->
          cond do
            t.merged_at != nil ->
              [
                {if(DateTime.diff(t.merged_at, t.approved, :second) <= limit,
                   do: :met,
                   else: :late
                 ), t}
                | found
              ]

            t.closed != nil ->
              found

            DateTime.diff(to, t.approved, :second) > limit ->
              [{:waiting, t} | found]

            true ->
              found
          end
      end

    sample = length(judged)
    missed = Enum.reject(judged, &(elem(&1, 0) == :met))

    attrs =
      if sample < @min_sample do
        %{unknown: too_few(sample, "tickets approved in it are merged or overdue")}
      else
        %{
          value: (sample - length(missed)) / sample,
          allowed: (1 - objectives.merge) * sample,
          used: length(missed),
          unit: "tickets",
          look_at: merge_look_at(missed, objectives.merge_hours),
          tickets:
            for {kind, t} <-
                  Enum.sort_by(missed, fn {_, t} -> DateTime.to_unix(t.approved) end)
                  |> Enum.take(3) do
              %{
                repository: t.repository,
                number: t.ticket,
                why:
                  if(kind == :waiting,
                    do:
                      "approved #{hours(DateTime.diff(to, t.approved, :second))} before the end of the window and not merged",
                    else:
                      "merged #{hours(DateTime.diff(t.merged_at, t.approved, :second))} after it was approved"
                  )
              }
            end
        }
      end

    indicator(
      "merge",
      "Approval to merge",
      "The share of tickets approved in the window that were merged within #{objectives.merge_hours} hours of approval. Approval is when the first run of the ticket was queued; merge is when its pull request merged. A ticket still unmerged after those hours counts as missed; one closed without a merge, or not yet old enough, is left out.",
      "At least #{percent(objectives.merge)} of those tickets merge within #{objectives.merge_hours} hours.",
      "Approval is read from the first run queued, which follows the label by the time intake takes to see it. A pull request that merges an epic's integration branch is not tied to the tickets under it, so those tickets are never counted as merged.",
      Map.merge(%{sample: sample, sample_unit: "tickets"}, attrs)
    )
  end

  defp merge_look_at([], _hours), do: []

  defp merge_look_at(missed, hours) do
    waiting = Enum.count(missed, &(elem(&1, 0) == :waiting))
    late = length(missed) - waiting

    [
      waiting > 0 &&
        "#{waiting} #{plural(waiting, "ticket")} still unmerged after #{hours} hours: look at what each waits for on the board",
      late > 0 &&
        "#{late} #{plural(late, "ticket")} merged, but later than #{hours} hours after approval"
    ]
    |> Enum.filter(& &1)
  end

  # The tickets whose first run was queued in the window, with when they merged.
  defp approved_tickets(from, to) do
    first =
      from w in Workload,
        where: change_run?(w.workload) and not revision?(w.workload),
        group_by: [w.repository, w.ticket_number],
        having: min(w.inserted_at) >= ^from and min(w.inserted_at) < ^to,
        select: %{
          repository: w.repository,
          ticket: w.ticket_number,
          approved: min(w.inserted_at),
          closed: max(w.ticket_closed_at),
          pr: max(pr_number(w.record))
        }

    Repo.all(
      from t in subquery(first),
        left_join: p in PullRequest,
        on: p.repository == t.repository and p.number == t.pr and p.state == "merged",
        select: %{
          repository: t.repository,
          ticket: t.ticket,
          approved: t.approved,
          closed: t.closed,
          merged_at: p.changed_at
        }
    )
  end

  # ---- the share of worker time wasted

  defp waste(from, to, objectives) do
    runs =
      for r <- ended_runs(from, to),
          seconds = DateTime.diff(r.finished_at, r.started_at, :second),
          do: {r, max(seconds, 0)}

    total = runs |> Enum.map(&elem(&1, 1)) |> Enum.sum()
    sample = length(runs)

    causes =
      for {r, seconds} <- runs, cause = wasted_by(r), seconds > 0, reduce: %{} do
        found -> Map.update(found, cause, seconds, &(&1 + seconds))
      end

    wasted = causes |> Map.values() |> Enum.sum()

    attrs =
      cond do
        sample < @min_sample ->
          %{unknown: too_few(sample, "runs ended")}

        total == 0 ->
          %{unknown: "the runs in the window took no recorded time"}

        true ->
          %{
            value: wasted / total,
            allowed: objectives.waste * total,
            used: wasted,
            unit: "seconds",
            look_at: waste_look_at(causes, total),
            extra: %{causes: causes, worker_seconds: total}
          }
      end

    indicator(
      "waste",
      "Worker time wasted",
      "The share of the time workers spent on runs that ended for a reason other than success: failed, timed out, lost, collided over what runs share, cancelled or stopped by the usage limit. Each run's time is its start to its end, so time a run waited is not worker time. Divided by the cause.",
      "No more than #{percent(objectives.waste)} of worker time is wasted.",
      "Time in a run that went on to succeed is counted as not wasted though some of it may have been lost to a retry inside the run. The time a worker stood idle is not worker time here.",
      Map.merge(%{sample: sample, sample_unit: "runs"}, attrs)
    )
  end

  defp wasted_by(%{state: "timed_out"}), do: "timed out"

  defp wasted_by(%{state: "failed", reason: reason}) do
    cond do
      Soak.lost?(reason) -> "lost"
      Soak.collided?(reason) -> "collided"
      true -> "failed"
    end
  end

  defp wasted_by(%{state: "cancelled"}), do: "cancelled"
  defp wasted_by(%{state: "limited"}), do: "stopped by the usage limit"
  defp wasted_by(_), do: nil

  defp waste_look_at(causes, total) when causes == %{},
    do: ["no worker time was wasted of #{hours(total)}"]

  defp waste_look_at(causes, total) do
    [{cause, seconds} | rest] = Enum.sort_by(causes, fn {cause, seconds} -> {-seconds, cause} end)

    [
      "the largest cause is #{cause}: #{hours(seconds)} of #{hours(total)} of worker time"
      | for({other, secs} <- rest, do: "#{other}: #{hours(secs)}")
    ]
  end

  defp hours(seconds), do: "#{:erlang.float_to_binary(seconds / 3600, decimals: 1)} hours"

  # ---- the availability of the control plane

  defp availability(from, to, objectives) do
    first = Repo.aggregate(LivenessBeat, :min, :at)

    attrs =
      cond do
        first == nil ->
          %{
            sample: 0,
            unknown:
              "no mark that the control plane was running has been recorded yet, so nothing is said"
          }

        true ->
          marked(max_time(first, from), to, objectives)
      end

    indicator(
      "availability",
      "Control plane availability",
      "The share of five-minute marks present, from the first mark in the window to its end. The control plane writes one mark every five minutes while it runs, so a missing mark is a time it was not running.",
      "At least #{percent(objectives.availability)} of marks are present.",
      "This is seen from inside: a control plane that was running but could not be reached from outside (a network or login fault, a dashboard that would not load) still leaves its marks and counts as available. " <>
        if(first,
          do: "Marks begin at #{DateTime.to_iso8601(first)}; before that nothing is known.",
          else: "Nothing is known until the job that writes the marks has run."
        ),
      Map.merge(%{sample_unit: "marks"}, attrs)
    )
  end

  defp max_time(a, b), do: if(DateTime.compare(a, b) == :gt, do: a, else: b)

  defp marked(observed_from, to, objectives) do
    unit = LivenessBeat.seconds()
    observed = DateTime.diff(to, observed_from, :second)

    if observed < @watched_for do
      %{
        sample: 0,
        unknown:
          "the control plane has been watched for #{div(observed, 3600)} hours in this window and a day is needed to say"
      }
    else
      beats =
        Repo.all(
          from b in LivenessBeat,
            where: b.at >= ^observed_from and b.at < ^to,
            order_by: b.at,
            select: b.at
        )

      expected = div(observed, unit)
      present = min(length(beats), expected)

      %{
        sample: expected,
        value: present / expected,
        allowed: (1 - objectives.availability) * expected,
        used: expected - present,
        unit: "marks",
        look_at: availability_look_at(gaps(beats, to, unit)),
        extra: %{observed_from: observed_from}
      }
    end
  end

  # The stretches with no mark, longest first: as many seconds as the marks missing in them.
  defp gaps(beats, to, unit) do
    ends = beats ++ [to]

    beats
    |> Enum.zip(tl(ends))
    |> Enum.flat_map(fn {last, next} ->
      silent = DateTime.diff(next, last, :second) - unit
      if silent > unit, do: [%{from: DateTime.add(last, unit), seconds: silent}], else: []
    end)
    |> Enum.sort_by(&(-&1.seconds))
  end

  defp availability_look_at([]), do: []

  defp availability_look_at(gaps) do
    for g <- Enum.take(gaps, 3),
        do:
          "no mark for #{hours(g.seconds)} from #{DateTime.to_iso8601(g.from)}: look at the platform's log of restarts and deploys then"
  end

  # ---- the spend for each ticket delivered

  defp spend(from, to, objectives) do
    delivered = merged_ticket_count(from, to)

    in_window =
      from e in SpendEntry,
        where: e.unit == "usd" and e.occurred_at >= ^from and e.occurred_at < ^to

    spent = Repo.one(from e in in_window, select: coalesce(sum(e.amount), 0.0))

    # Only the three costliest tickets are named, so the rest are never read.
    costliest =
      Repo.all(
        from e in in_window,
          group_by: [e.repository, e.ticket_number],
          order_by: [desc: sum(e.amount), asc: e.repository, asc: e.ticket_number],
          limit: 3,
          select: {e.repository, e.ticket_number, sum(e.amount)}
      )

    attrs =
      if delivered < @min_sample do
        %{
          unknown:
            "#{delivered} #{plural(delivered, "ticket")} " <>
              "#{if delivered == 1, do: "was", else: "were"} delivered in the window and at least #{@min_sample} are needed to say; " <>
              "$#{:erlang.float_to_binary(spent * 1.0, decimals: 2)} was spent"
        }
      else
        %{
          value: spent / delivered,
          allowed: objectives.spend_usd * delivered,
          used: spent,
          unit: "usd",
          look_at: [
            "$#{:erlang.float_to_binary(spent * 1.0, decimals: 2)} was spent over #{delivered} tickets delivered, against $#{:erlang.float_to_binary(objectives.spend_usd * delivered, decimals: 2)} allowed"
          ],
          tickets:
            costliest
            |> Enum.map(fn {repository, number, amount} ->
              %{
                repository: repository,
                number: number,
                why: "$#{:erlang.float_to_binary(amount * 1.0, decimals: 2)} spent"
              }
            end)
        }
      end

    indicator(
      "spend",
      "Spend for each ticket delivered",
      "The dollars the spend ledger records in the window, on every ticket and every kind of run, divided by the number of tickets whose pull request merged in the window. What was spent on work that failed, or on tickets not yet merged, counts: it is the cost of what was delivered.",
      "No more than $#{:erlang.float_to_binary(objectives.spend_usd * 1.0, decimals: 2)} for each ticket delivered.",
      "Only dollars are counted: a unit is never converted, so a run that reports tokens only costs nothing here. A ticket delivered through an epic's integration branch is not counted as delivered.",
      Map.merge(%{sample: delivered, sample_unit: "tickets"}, attrs)
    )
  end

  # How many tickets had their pull request merge in the window.
  defp merged_ticket_count(from, to) do
    Repo.one(
      from p in PullRequest,
        join: w in Workload,
        on: w.repository == p.repository and pr_number(w.record) == p.number,
        where: p.state == "merged" and p.changed_at >= ^from and p.changed_at < ^to,
        select: count(fragment("DISTINCT (?, ?)", w.repository, w.ticket_number))
    )
  end

  # ---- shared

  # The runs that started in the window and have ended: the columns a reading needs, and not the
  # request or the record.
  defp ended_runs(from, to, options \\ []) do
    query =
      from w in Workload,
        where: not is_nil(w.started_at) and w.started_at >= ^from and w.started_at < ^to,
        where: not is_nil(w.finished_at)

    # The runs that make a change and end for a reason of the work, chosen in the database.
    query =
      if options[:changes_only],
        do: from(w in query, where: change_run?(w.workload) and w.state in ^@change_ended),
        else: query

    Repo.all(
      from w in query,
        select: %{
          repository: w.repository,
          ticket_number: w.ticket_number,
          state: w.state,
          reason: w.reason,
          started_at: w.started_at,
          finished_at: w.finished_at,
          change: change_run?(w.workload)
        }
    )
  end

  defp percent(share), do: "#{trim(share * 100)}%"

  defp trim(number), do: number |> Float.round(2) |> to_string() |> String.replace(~r/\.0$/, "")
end
