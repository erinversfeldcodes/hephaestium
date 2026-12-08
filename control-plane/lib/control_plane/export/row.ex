defmodule ControlPlane.Export.Row do
  @moduledoc """
  What every table's rows have in common: the keys that let one table be joined to another, the
  ticket key, agent text as the reads of it give it, and where a page of rows ends.
  """

  alias ControlPlane.{Account, Workload}

  @keys [:workload_id, :repository, :ticket_number, :ticket_key]

  @doc "The columns every row of a workload carries."
  @spec key_columns() :: [atom()]
  def key_columns, do: @keys

  # The keys every row of a workload carries.
  def keys(%Workload{} = w) do
    ticket = w.workload["ticket"] || %{}

    %{
      workload_id: w.id,
      repository: w.repository,
      ticket_number: w.ticket_number,
      ticket_key: ticket_key(w.repository, w.ticket_number, ticket["key"])
    }
  end

  def ticket_key(repository, number, key) when key in [nil, ""], do: "#{repository}##{number}"

  def ticket_key(_repository, _number, key), do: key

  # Agent text as the reads of it give it: cleaned of terminal escapes, and nothing when empty.
  def text(value) when is_binary(value) do
    case value |> Account.clean() |> String.trim() do
      "" -> nil
      cleaned -> cleaned
    end
  end

  def text(_), do: nil

  @doc """
  Take the first `limit` of rows given with the place each has, and say the place of the one
  after them, where the page that ends here goes on from.
  """
  @spec split([{term(), map()}], pos_integer()) :: {[map()], term()}
  def split(taken, limit) do
    {rows, rest} = Enum.split(taken, limit)

    next =
      case rest do
        [{place, _} | _] -> place
        [] -> nil
      end

    {Enum.map(rows, &elem(&1, 1)), next}
  end
end
