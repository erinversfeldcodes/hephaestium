defmodule ControlPlane.CancelClaimRaceTest do
  @moduledoc """
  Cancelling queued work and a worker claiming it exclude each other on the workload's row.
  Another connection holds the row and changes the workload as one side would, and the other
  side, running meanwhile, must see what it did.
  """

  use ControlPlane.DataCase

  import ControlPlane.Fixtures
  import Ecto.Query

  alias ControlPlane.{DeviceTokens, Leases, Repo, Workload, Workloads}
  alias Ecto.Adapters.SQL.Sandbox

  @repo "erinversfeldcodes/gazebolang"

  setup do
    {id, token} =
      Sandbox.unboxed_run(Repo, fn ->
        document = workload()
        {:ok, record} = Workloads.create(document)
        {:ok, %{record: device}} = DeviceTokens.issue(document["approval"]["approvedBy"], "race")
        {record.id, device}
      end)

    on_exit(fn ->
      Sandbox.unboxed_run(Repo, fn ->
        Repo.query!("DELETE FROM oban_jobs WHERE args->>'workload_id' = $1", [id])
        Repo.query!("DELETE FROM workloads WHERE id = $1", [Ecto.UUID.dump!(id)])
        Repo.query!("DELETE FROM device_tokens WHERE name = 'race'")
      end)
    end)

    %{id: id, token: token}
  end

  # Hold the row, then set the state and let go when told to.
  defp holding(id, state) do
    parent = self()

    task =
      Task.async(fn ->
        Sandbox.unboxed_run(Repo, fn ->
          Repo.transaction(fn ->
            Repo.query!("SELECT 1 FROM workloads WHERE id = $1 FOR UPDATE", [Ecto.UUID.dump!(id)])
            send(parent, :held)

            receive do
              :go ->
                Repo.update_all(from(w in Workload, where: w.id == ^id), set: [state: state])
            end
          end)
        end)
      end)

    assert_receive :held, 5_000
    task
  end

  test "cancelling waits for a claim in progress and leaves what it took", %{id: id} do
    claiming = holding(id, "preparing")

    cancelling =
      Task.async(fn ->
        Sandbox.unboxed_run(Repo, fn -> Leases.cancel_queued(@repo, 12, "closed") end)
      end)

    # The cancel has read the workload as queued and is waiting on the row the claim holds.
    ControlPlane.LockWaiting.until_blocked(1)
    send(claiming.pid, :go)
    Task.await(claiming, 5_000)

    assert Task.await(cancelling, 5_000) == []
    assert "preparing" = Sandbox.unboxed_run(Repo, fn -> Workloads.get(id).state end)
  end

  test "a claim passes over work that is being cancelled", %{id: id, token: token} do
    cancelling = holding(id, "cancelled")

    claim =
      Task.async(fn -> Sandbox.unboxed_run(Repo, fn -> Leases.claim(token) end) end)

    assert Task.await(claim, 5_000) == :none
    send(cancelling.pid, :go)
    Task.await(cancelling, 5_000)
  end
end
