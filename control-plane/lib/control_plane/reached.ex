defmodule ControlPlane.Reached do
  @moduledoc """
  What a run's agent reached beyond its workspace, as its record says: how many subagents it
  started, and each search and page it looked up, in order.

  The executor writes a count of zero and an empty list as nothing, so an absent field is read in
  one of two ways. A run made before the executor wrote the fields says it was not recorded
  (`nil`), which is not the same as a run that reached nothing. A run made after them, with
  neither in its record, reached nothing. A run that has no record yet says nothing.

  The pages and the queries are what the agent chose to look up, so they are cleaned of terminal
  escapes as the other text of the agent is, and the export gives them only when the agent's text
  is asked for.
  """

  alias ControlPlane.{Account, Workload}

  # The day the executor began to write the fields. A run made before it was kept without them.
  @written_since ~U[2026-12-04 00:00:00Z]

  @type reached :: %{kind: String.t() | nil, target: String.t()}

  @doc "How many subagents the run started: a count, or `nil` where that was not recorded."
  @spec subagents_started(%Workload{}) :: non_neg_integer() | nil
  def subagents_started(%Workload{record: %{} = record} = w) do
    case record["subagentsStarted"] do
      nil -> if written?(w, record), do: 0
      count -> whole(count)
    end
  end

  def subagents_started(%Workload{}), do: nil

  @doc "What the run looked up, in order: a list, or `nil` where that was not recorded."
  @spec reached(%Workload{}) :: [reached()] | nil
  def reached(%Workload{record: %{} = record} = w) do
    case record["reached"] do
      [_ | _] = reached -> for %{} = r <- reached, do: entry(r)
      _ -> if written?(w, record), do: []
    end
  end

  def reached(%Workload{}), do: nil

  @doc "What the run looked up as one line each, as the export gives it."
  @spec lines(%Workload{}) :: [String.t()] | nil
  def lines(%Workload{} = w) do
    with reached when is_list(reached) <- reached(w),
         do: for(r <- reached, do: "#{r.kind}: #{r.target}")
  end

  # A record with either field was written by an executor that knows them; one with neither is
  # read by when the run was made.
  defp written?(%Workload{inserted_at: at}, record) do
    Map.has_key?(record, "subagentsStarted") or Map.has_key?(record, "reached") or
      DateTime.compare(at, @written_since) != :lt
  end

  defp entry(r), do: %{kind: text(r["kind"]), target: text(r["target"]) || ""}

  defp text(value) when is_binary(value), do: Account.clean(value)
  defp text(_), do: nil

  defp whole(count) when is_integer(count) and count >= 0, do: count

  defp whole(count) when is_binary(count) do
    case Integer.parse(count) do
      {number, ""} when number >= 0 -> number
      _ -> 0
    end
  end

  defp whole(_), do: 0
end
