defmodule ControlPlane.QueueRaceTest do
  @moduledoc """
  Moves and claims are made one after another, under one lock. Another connection holds it
  while two moves are asked for, and the order they leave is one of the two meant.
  """

  use ControlPlane.DataCase

  import ControlPlane.Fixtures

  alias ControlPlane.{Queue, Repo, Workloads}
  alias Ecto.Adapters.SQL.Sandbox

  setup do
    ids =
      Sandbox.unboxed_run(Repo, fn ->
        for number <- 1..3 do
          document = workload() |> put_in(["ticket", "number"], Integer.to_string(number))
          {:ok, record} = Workloads.create(Map.put(document, "id", Ecto.UUID.generate()))
          record.id
        end
      end)

    on_exit(fn ->
      Sandbox.unboxed_run(Repo, fn ->
        for id <- ids do
          Repo.query!("DELETE FROM oban_jobs WHERE args->>'workload_id' = $1", [id])
          Repo.query!("DELETE FROM queue_moves WHERE workload_id = $1", [Ecto.UUID.dump!(id)])
          Repo.query!("DELETE FROM workloads WHERE id = $1", [Ecto.UUID.dump!(id)])
        end
      end)
    end)

    %{ids: ids}
  end

  test "of two moves at the same moment, the order is one of the two meant", %{ids: [a, b, c]} do
    parent = self()

    holder =
      Task.async(fn ->
        Sandbox.unboxed_run(Repo, fn ->
          Repo.transaction(fn ->
            :ok = Workloads.lock_claims()
            send(parent, :held)

            receive do
              :go -> :ok
            end
          end)
        end)
      end)

    assert_receive :held, 5_000

    moves =
      for id <- [b, c] do
        Task.async(fn ->
          Sandbox.unboxed_run(Repo, fn -> Queue.move(id, %{"to" => "top"}, "octocat") end)
        end)
      end

    ControlPlane.LockWaiting.until_blocked(2)
    assert Enum.all?(moves, &(Task.yield(&1, 0) == nil)), "a move did not wait for the lock"
    send(holder.pid, :go)
    Task.await(holder, 5_000)

    assert Enum.map(moves, &Task.await(&1, 5_000)) == [:ok, :ok]
    listed = Sandbox.unboxed_run(Repo, fn -> Enum.map(Queue.list(), & &1.id) end)
    assert listed in [[b, c, a], [c, b, a]], inspect(listed)
  end

  test "a move of a run that a claim took in the meantime is refused, and moves nothing", %{
    ids: [a, b, _c]
  } do
    parent = self()

    # A claim, as it is made: under the lock, the run it takes leaves the queue.
    claiming =
      Task.async(fn ->
        Sandbox.unboxed_run(Repo, fn ->
          Repo.transaction(fn ->
            :ok = Workloads.lock_claims()

            Repo.query!("UPDATE workloads SET state = 'preparing' WHERE id = $1", [
              Ecto.UUID.dump!(b)
            ])

            send(parent, :held)

            receive do
              :go -> :ok
            end
          end)
        end)
      end)

    assert_receive :held, 5_000

    moving =
      Task.async(fn ->
        Sandbox.unboxed_run(Repo, fn -> Queue.move(b, %{"to" => "top"}, "octocat") end)
      end)

    ControlPlane.LockWaiting.until_blocked(1)
    send(claiming.pid, :go)
    Task.await(claiming, 5_000)

    assert Task.await(moving, 5_000) == {:error, :not_waiting}

    moves =
      Sandbox.unboxed_run(Repo, fn -> Repo.query!("SELECT count(*) FROM queue_moves").rows end)

    assert moves == [[0]], "nothing was recorded as moved"
    listed = Sandbox.unboxed_run(Repo, fn -> Enum.map(Queue.list(), & &1.id) end)
    assert a in listed and b not in listed
  end
end
