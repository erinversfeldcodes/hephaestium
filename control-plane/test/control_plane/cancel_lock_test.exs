defmodule ControlPlane.CancelLockTest do
  @moduledoc """
  A cancel waits for the workload's row lock, so a claim made at the same moment either finishes
  first (and the cancel is then a request) or finds the workload cancelled. The two calls run on
  connections of their own, as the sandbox's shared connection would serialise them and hide a
  missing lock.
  """

  use ExUnit.Case, async: false

  import Ecto.Query

  alias ControlPlane.{Fixtures, Leases, Repo, StandInGitHub, Workload, Workloads}

  setup do
    Ecto.Adapters.SQL.Sandbox.mode(Repo, :auto)
    dir = Path.join(System.tmp_dir!(), "cp-lock-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [])

    {:ok, created} = Workloads.create(Fixtures.workload())

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      File.rm_rf(dir)
      Ecto.Adapters.SQL.Sandbox.mode(Repo, :auto)
      Repo.delete_all(from(w in Workload, where: w.id == ^created.id))
      Ecto.Adapters.SQL.Sandbox.mode(Repo, :manual)
    end)

    %{id: created.id}
  end

  test "a cancel waits while another connection holds the workload's row", %{id: id} do
    parent = self()

    holder =
      Task.async(fn ->
        Repo.transaction(fn ->
          Repo.one(from w in Workload, where: w.id == ^id, select: w.id, lock: "FOR UPDATE")
          send(parent, :locked)

          receive do
            :release -> Workloads.claim(id)
          end
        end)
      end)

    assert_receive :locked, 5_000
    cancelling = Task.async(fn -> Leases.cancel(id, "octocat") end)

    assert Task.yield(cancelling, 300) == nil

    send(holder.pid, :release)
    assert {:ok, {:ok, _}} = Task.await(holder)
    refute Task.await(cancelling) == {:ok, :cancelled}
    assert Repo.get!(Workload, id).state == "preparing"
  end
end
