defmodule ControlPlane.Queue do
  @moduledoc """
  The runs waiting to be given, in the order they would be, and a person's moving of them.
  A move pins: pinned runs come first, in the person's order, and are never moved by a due
  time. Only as many are pinned as it takes to give the order asked for.
  """

  import Ecto.Query

  alias ControlPlane.{
    Repo,
    Scheduling,
    Workload,
    WorkloadView,
    WorkloadKind,
    WorkloadLease,
    Workloads
  }

  @doc "The waiting runs, in the order a worker that could take any of them would be given them."
  @spec list() :: [map()]
  def list do
    context = Scheduling.context()

    for workload <- waiting() do
      %{
        id: workload.id,
        repository: workload.repository,
        ticket: workload.ticket_number,
        title: WorkloadView.ticket_title(workload),
        kind: WorkloadKind.of(workload.workload),
        lens: WorkloadView.lens(workload),
        created_at: workload.inserted_at,
        due_at: workload.due_at,
        pinned: workload.pin_position != nil,
        waits_for: Scheduling.held(workload, context) || "a free worker"
      }
    end
  end

  # In the order a claim takes them.
  defp waiting do
    Repo.all(
      from w in Workload,
        left_join: l in WorkloadLease,
        on: l.workload_id == w.id and l.active,
        where: w.state == "queued" and is_nil(l.workload_id),
        order_by: [
          asc_nulls_last: w.pin_position,
          asc: w.due_at,
          asc: w.inserted_at,
          asc: w.ticket_number,
          asc: w.id
        ]
    )
  end

  @doc """
  Move a waiting run: `%{"to" => "top" | "bottom"}`, `%{"up" => n}`, `%{"down" => n}`, or
  `%{"before" => id}` / `%{"after" => id}`. It is made under the lock claims are made under, so
  a run claimed at this moment is refused and two moves are made one after the other.
  """
  @spec move(Ecto.UUID.t(), map(), String.t()) ::
          :ok | {:error, :unknown | :not_waiting | :bad_move}
  def move(id, move, login) do
    {:ok, result} =
      Repo.transaction(fn ->
        :ok = Workloads.lock_claims()
        place(waiting(), id, move, login)
      end)

    result
  end

  # Put the run where the move says in the order a claim takes, and keep that order.
  defp place(waiting, id, move, login) do
    with {:ok, from} <- position_of(waiting, id),
         {moved, rest} = List.pop_at(waiting, from),
         {:ok, to} <- target_of(move, from, rest) do
      pin(List.insert_at(rest, to, moved), to)
      exempt(moved, to < from)
      record(id, login, from + 1, to + 1)
      :ok
    end
  end

  defp position_of(waiting, id) do
    case Enum.find_index(waiting, &(&1.id == id)) do
      nil -> if Workloads.get(id), do: {:error, :not_waiting}, else: {:error, :unknown}
      at -> {:ok, at}
    end
  end

  defp target_of(move, from, rest) do
    case target(move, from, rest) do
      nil -> {:error, :bad_move}
      to -> {:ok, to}
    end
  end

  # A run a person moved earlier may start over the limit on open tickets. Those pinned only
  # to hold their places may not, and neither may one moved later.
  defp exempt(%{id: id}, earlier?) do
    Repo.update_all(from(w in Workload, where: w.id == ^id), set: [exempt_from_limit: earlier?])
  end

  # Where in the list without it the run is to be put.
  defp target(%{"to" => "top"}, _from, _rest), do: 0
  defp target(%{"to" => "bottom"}, _from, rest), do: length(rest)
  defp target(%{"up" => n}, from, _rest) when is_integer(n) and n > 0, do: max(from - n, 0)

  defp target(%{"down" => n}, from, rest) when is_integer(n) and n > 0,
    do: min(from + n, length(rest))

  defp target(%{"before" => other}, _from, rest), do: Enum.find_index(rest, &(&1.id == other))

  defp target(%{"after" => other}, _from, rest) do
    case Enum.find_index(rest, &(&1.id == other)) do
      nil -> nil
      at -> at + 1
    end
  end

  defp target(_, _, _), do: nil

  # Pin the least that gives this order: everything down to the moved run and to the last one
  # already pinned, and then down until what is left is in the order its due times give.
  defp pin(order, moved_to) do
    last_pinned =
      for({w, i} <- Enum.with_index(order), w.pin_position, do: i)
      |> Enum.max(fn -> -1 end)

    least = max(moved_to, last_pinned) + 1

    count =
      Enum.find(least..length(order), fn count ->
        left = Enum.drop(order, count)
        left == Enum.sort_by(left, &due_order/1)
      end)

    for {workload, position} <- Enum.with_index(Enum.take(order, count), 1) do
      Repo.update_all(from(w in Workload, where: w.id == ^workload.id),
        set: [pin_position: position]
      )
    end
  end

  defp due_order(w),
    do:
      {DateTime.to_unix(w.due_at, :microsecond), DateTime.to_unix(w.inserted_at, :microsecond),
       w.ticket_number, w.id}

  defp record(id, login, from, to) do
    Repo.insert_all(ControlPlane.QueueMove, [
      %{
        workload_id: id,
        login: login,
        from_position: from,
        to_position: to,
        moved_at: DateTime.utc_now()
      }
    ])
  end
end
