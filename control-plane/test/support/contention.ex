defmodule ControlPlane.Contention do
  @moduledoc """
  Two callers on two real connections, both held at a row until each is waiting for it, so
  that what only one of them may do is tried by both at once. Calling one after the other
  proves nothing of a race.
  """

  import ExUnit.Assertions
  import ExUnit.Callbacks, only: [on_exit: 1]

  alias Ecto.Adapters.SQL.Sandbox
  alias ControlPlane.Repo

  @doc """
  Make a row with `make`, outside the test's own transaction, and call `act` twice at once
  while the row is locked. `act` is given the row's id and the test's process. Returns what
  the two calls returned.
  """
  def assert_one_of_two(make, act) do
    parent = self()
    id = Sandbox.unboxed_run(Repo, make)

    # Rows made here are committed and outlive the test's transaction. A caller must give the
    # row no event, since events cannot be deleted.
    on_exit(fn ->
      Sandbox.unboxed_run(Repo, fn ->
        bytes = Ecto.UUID.dump!(id)
        family = "SELECT id FROM workloads WHERE parent_id = $1 OR id = $1"

        Repo.query!(
          "DELETE FROM oban_jobs WHERE args->>'workload_id' IN (SELECT id::text FROM (#{family}) f)",
          [bytes]
        )

        Repo.query!("DELETE FROM workloads WHERE parent_id = $1", [bytes])
        Repo.query!("DELETE FROM workloads WHERE id = $1", [bytes])
      end)
    end)

    holder =
      Task.async(fn ->
        Sandbox.unboxed_run(Repo, fn ->
          Repo.transaction(fn ->
            Repo.query!("SELECT 1 FROM workloads WHERE id = $1 FOR UPDATE", [Ecto.UUID.dump!(id)])
            send(parent, :locked)

            receive do
              :release -> :ok
            end
          end)
        end)
      end)

    assert_receive :locked, 5_000

    callers =
      for _ <- 1..2 do
        Task.async(fn -> Sandbox.unboxed_run(Repo, fn -> act.(id, parent) end) end)
      end

    await_waiting(2, 100)
    send(holder.pid, :release)
    Task.await(holder, 5_000)
    Enum.map(callers, &Task.await(&1, 5_000))
  end

  # Until the database says this many sessions wait on a lock.
  defp await_waiting(count, tries) do
    %{rows: [[waiting]]} =
      Sandbox.unboxed_run(Repo, fn ->
        Repo.query!(
          "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'"
        )
      end)

    cond do
      waiting >= count ->
        :ok

      tries == 0 ->
        flunk("only #{waiting} of #{count} callers reached the lock")

      true ->
        Process.sleep(50)
        await_waiting(count, tries - 1)
    end
  end
end
