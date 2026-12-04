defmodule ControlPlane.LockWaiting do
  @moduledoc """
  For a test that races two database sessions: wait until that many are really waiting for a lock
  another holds, which is what the test means by "the other side has got as far as the row", and
  not for a time that a slow machine may not be enough of.
  """

  alias Ecto.Adapters.SQL.Sandbox
  alias ControlPlane.Repo

  @doc "Poll until at least `count` backends wait on a lock, or fail after `timeout` milliseconds."
  @spec until_blocked(pos_integer(), non_neg_integer()) :: :ok
  def until_blocked(count, timeout \\ 5_000) do
    deadline = System.monotonic_time(:millisecond) + timeout
    wait(count, deadline)
  end

  defp wait(count, deadline) do
    waiting =
      Sandbox.unboxed_run(Repo, fn ->
        %{rows: [[n]]} =
          Repo.query!(
            "SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND datname = current_database()"
          )

        n
      end)

    cond do
      waiting >= count ->
        :ok

      System.monotonic_time(:millisecond) > deadline ->
        raise "#{waiting} of #{count} sessions came to wait on the lock"

      true ->
        Process.sleep(10)
        wait(count, deadline)
    end
  end
end
