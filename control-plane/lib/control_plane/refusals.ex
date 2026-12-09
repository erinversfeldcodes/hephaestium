defmodule ControlPlane.Refusals do
  @moduledoc """
  What the guardrails turned away, counted for each day.

  The executor writes on a run's record each action it knows was refused (a call of a tool its
  settings deny, a page on a host nobody named, an observation that was not switched on, a load the
  helper would not make), with the layer that refused it. This reads them from the records of the
  runs that ended in each day. What the agent's runtime refuses by itself is not in a record, so
  the counts are a floor and not the number of refusals there were.
  """

  alias ControlPlane.Workloads

  @doc "The refusals of the `days` days that end with the day of `now`, one entry for each day."
  @spec per_day(DateTime.t(), pos_integer()) :: %{total: non_neg_integer(), days: [map()]}
  def per_day(%DateTime{} = now, days) when days > 0 do
    last = DateTime.to_date(now)
    first = Date.add(last, -(days - 1))
    from = DateTime.new!(first, ~T[00:00:00], "Etc/UTC")

    counted =
      Workloads.refusals_by_day(from, now)
      |> Enum.group_by(&elem(&1, 0), fn {_, layer, count} -> {layer || "unknown", count} end)

    days_list =
      for day <- Date.range(first, last) do
        by_layer = counted |> Map.get(day, []) |> Map.new()
        %{day: day, count: by_layer |> Map.values() |> Enum.sum(), by_layer: by_layer}
      end

    %{total: days_list |> Enum.map(& &1.count) |> Enum.sum(), days: days_list}
  end
end
