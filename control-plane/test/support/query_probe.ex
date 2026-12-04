defmodule ControlPlane.QueryProbe do
  @moduledoc """
  For a test of what a pass reads: what leaves the database is the columns of each result, so
  those are what a test looks at, and not the text of the statement.
  """

  @doc "The columns of each query's result that ran while `fun` ran, oldest first."
  @spec columns_returned((-> term())) :: [[String.t()]]
  def columns_returned(fun) do
    test = self()
    id = {__MODULE__, System.unique_integer()}

    :telemetry.attach(
      id,
      [:control_plane, :repo, :query],
      fn _event, _measurements, meta, _config ->
        case meta.result do
          {:ok, %{columns: columns}} when is_list(columns) -> send(test, {:columns, columns})
          _ -> :ok
        end
      end,
      nil
    )

    try do
      fun.()
    after
      :telemetry.detach(id)
    end

    received([])
  end

  defp received(found) do
    receive do
      {:columns, columns} -> received([columns | found])
    after
      0 -> Enum.reverse(found)
    end
  end
end
