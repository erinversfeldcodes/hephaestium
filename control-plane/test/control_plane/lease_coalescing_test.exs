defmodule ControlPlane.LeaseCoalescingTest do
  @moduledoc """
  A heartbeat or an event that finds the lease refreshed a moment ago writes nothing, and the
  window inside which that holds is always short of the lease's own length, so coalescing can
  never keep a lease from lapsing.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{DeviceTokens, Leases, Repo, Workloads, WorkloadLease}

  @person "erinversfeldcodes"

  setup do
    previous = Application.get_env(:control_plane, :executor_link)
    Application.put_env(:control_plane, :executor_link, enabled: true, lease_seconds: 120)

    on_exit(fn ->
      if previous,
        do: Application.put_env(:control_plane, :executor_link, previous),
        else: Application.delete_env(:control_plane, :executor_link)
    end)

    {:ok, %{record: token}} = DeviceTokens.issue(@person, "laptop")

    {:ok, created} =
      workload() |> put_in(["approval", "approvedBy"], @person) |> Workloads.create()

    {:ok, _} = Leases.claim(token)
    %{token: token, id: created.id}
  end

  defp lease(id), do: Repo.get(WorkloadLease, id)

  # The lease as it stood `seconds` after the last refresh, which made it a full lease long.
  defp refreshed(id, seconds_ago) do
    now = DateTime.utc_now()

    Repo.update_all(from(l in WorkloadLease, where: l.workload_id == ^id),
      set: [
        expires_at: DateTime.add(now, 120 - seconds_ago, :second),
        updated_at: DateTime.add(now, -seconds_ago, :second)
      ]
    )

    lease(id)
  end

  test "a heartbeat that finds the lease just refreshed writes nothing", %{token: token, id: id} do
    before = refreshed(id, 2)

    assert {:ok, at} = Leases.heartbeat(token, id)

    assert at == before.expires_at
    assert lease(id) == before
  end

  test "a heartbeat after the window moves the end on and writes", %{token: token, id: id} do
    before = refreshed(id, 60)

    assert {:ok, at} = Leases.heartbeat(token, id)

    assert DateTime.compare(at, before.expires_at) == :gt
    assert lease(id).expires_at == at
  end

  test "the window is clamped to a third of the lease, whatever it is set to" do
    Application.put_env(:control_plane, :executor_link,
      enabled: true,
      lease_seconds: 120,
      heartbeat_window_seconds: 600
    )

    assert Leases.heartbeat_window_ms() == 40_000

    Application.put_env(:control_plane, :executor_link,
      enabled: true,
      lease_seconds: 120,
      heartbeat_window_seconds: 5
    )

    assert Leases.heartbeat_window_ms() == 5_000
  end

  test "a window set wider than the lease still lets the lease be moved on", %{
    token: token,
    id: id
  } do
    Application.put_env(:control_plane, :executor_link,
      enabled: true,
      lease_seconds: 120,
      heartbeat_window_seconds: 600
    )

    before = refreshed(id, 60)

    assert {:ok, at} = Leases.heartbeat(token, id)
    assert DateTime.compare(at, before.expires_at) == :gt
  end
end
