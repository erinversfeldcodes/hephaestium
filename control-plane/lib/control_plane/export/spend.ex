defmodule ControlPlane.Export.Spend do
  @moduledoc """
  The table of the spend ledger, in the order its rows were made.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, SpendEntry, Workload}
  alias ControlPlane.Export.Row

  @columns [:id | Row.key_columns()] ++
             [
               :epic_number,
               :pull_request_number,
               :branch,
               :step,
               :kind,
               :lens,
               :round,
               :unit,
               :source,
               :amount,
               :input,
               :output,
               :cache_creation,
               :cache_read,
               :runtime,
               :model,
               :occurred_at
             ]

  @doc "The columns of the table, in order."
  @spec columns() :: [atom()]
  def columns, do: @columns

  @doc "The columns added when the agent's own text is asked for."
  @spec agent_columns() :: [atom()]
  def agent_columns, do: []

  # The spend ledger's rows, in the order they were made. A row is its own place: the time it
  # happened and its id.
  def rows(request) do
    query =
      from e in SpendEntry,
        left_join: w in Workload,
        on: w.id == e.workload_id,
        where: e.occurred_at >= ^request.from and e.occurred_at < ^request.to,
        order_by: [e.occurred_at, e.id],
        limit: ^(request.limit + 1),
        select: {e, fragment("?#>>'{ticket,key}'", w.workload)}

    query =
      case request.after do
        nil ->
          query

        {at, id, _} ->
          from [e, _] in query,
            where: fragment("(?, ?) >= (?, ?)", e.occurred_at, e.id, ^at, type(^id, :binary_id))
      end

    taken =
      for {entry, key} <- Repo.all(query) do
        {{entry.occurred_at, entry.id, 0}, spend_row(entry, key)}
      end

    Row.split(taken, request.limit)
  end

  defp spend_row(%SpendEntry{} = e, key) do
    %{
      id: e.id,
      workload_id: e.workload_id,
      repository: e.repository,
      ticket_number: e.ticket_number,
      ticket_key: Row.ticket_key(e.repository, e.ticket_number, key),
      epic_number: e.epic_number,
      pull_request_number: e.pull_request_number,
      branch: e.branch,
      step: e.step,
      kind: e.kind,
      lens: e.lens,
      round: e.round,
      unit: e.unit,
      source: e.source,
      amount: e.amount,
      input: e.input,
      output: e.output,
      cache_creation: e.cache_creation,
      cache_read: e.cache_read,
      runtime: e.runtime,
      model: e.model,
      occurred_at: e.occurred_at
    }
  end
end
