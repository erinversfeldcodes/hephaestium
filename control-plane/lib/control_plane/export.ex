defmodule ControlPlane.Export do
  @moduledoc """
  The record as tables a person can load into a spreadsheet or a database: runs, the skills
  they loaded, findings, verdicts and spend rows. Each table is read on its own and every row
  carries the keys the others do, so they join:

    * `workload_id`: the run, the same in every table;
    * `ticket_key`: the ticket, the tracker's own key where it has one (a Jira key, say) and
      `owner/name#number` otherwise, so two repositories' ticket 12 are not one ticket;
    * `repository` and `ticket_number`, for a join that wants them apart.

  What an agent wrote is left out. A run's reason, a finding's title, evidence and revision, a
  review's notes and what a requirement says are columns only when `include=agent_text` is
  asked for, and then they are as the agent-text reads give them, cleaned of terminal escapes.
  Both repositories are public, so the export is served only behind the login.

  One request is bounded: a range of at most 31 days, and at most a stated number of rows.
  A request that stopped at the row cap says where to go on, as a cursor to give back as
  `after`; going on from it reads every row once, in the order the rows were made.

  A request is read by `ControlPlane.Export.Request`, each table is its own module under this
  one, and a page is written as CSV by `ControlPlane.Export.Csv`.
  """

  alias ControlPlane.Export
  alias ControlPlane.Export.{Request, Row}
  alias ControlPlane.Workloads

  # How many workloads are read at a time while a page of rows is filled.
  @chunk 200

  @tables %{
    "runs" => Export.Runs,
    "skills" => Export.Skills,
    "findings" => Export.Findings,
    "verdicts" => Export.Verdicts,
    "spend" => Export.Spend
  }

  @doc """
  One page of a table: its columns, its rows as maps, and the cursor to go on from (nil when
  this page reaches the end of the range).
  """
  @spec page(Request.t()) :: %{
          table: String.t(),
          columns: [atom()],
          rows: [map()],
          next: nil | String.t()
        }
  def page(%{table: table} = request) do
    resource = Map.fetch!(@tables, table)
    columns = resource.columns() ++ if(request.agent_text, do: resource.agent_columns(), else: [])

    {rows, next} =
      case table do
        "spend" -> Export.Spend.rows(request)
        _ -> workload_rows(request)
      end

    %{
      table: table,
      columns: columns,
      rows: Enum.map(rows, &Map.take(&1, columns)),
      next: next && Request.encode(next)
    }
  end

  # Rows of a table made from workloads: one workload gives none, one or several, each with its
  # place (the workload's made-at time and id, and which of its rows it is), so that a page that
  # ends inside a workload goes on from the next row of it.
  defp workload_rows(request) do
    {position, skip} =
      case request.after do
        nil -> {nil, 0}
        {at, id, n} -> {{at, id}, n}
      end

    taken =
      Stream.resource(
        fn -> {position, true} end,
        fn
          :done ->
            {:halt, :done}

          {position, inclusive} ->
            batch =
              Workloads.between(
                request.from,
                request.to,
                position,
                inclusive,
                @chunk,
                @tables[request.table].parts()
              )

            case List.last(batch) do
              nil -> {:halt, :done}
              _ when length(batch) < @chunk -> {batch, :done}
              last -> {batch, {{last.inserted_at, last.id}, false}}
            end
        end,
        fn _ -> :ok end
      )
      |> Stream.flat_map(fn workload ->
        workload
        |> workload_table(request)
        |> Enum.with_index()
        |> Enum.map(fn {row, n} -> {{workload.inserted_at, workload.id, n}, row} end)
      end)
      |> Stream.reject(fn {{at, id, n}, _} -> position == {at, id} and n < skip end)
      |> Enum.take(request.limit + 1)

    Row.split(taken, request.limit)
  end

  defp workload_table(workload, request),
    do: Map.fetch!(@tables, request.table).rows(workload, request.agent_text)
end
