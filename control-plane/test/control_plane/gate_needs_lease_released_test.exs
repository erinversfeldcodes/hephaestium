defmodule ControlPlane.GateNeedsLeaseReleasedTest do
  @moduledoc """
  A pull request is opened, and a ticket settled, only for a workload no executor still holds:
  one whose lease lapsed or is still running has not yet said how it ended, so nothing lands for
  it until the lease is let go.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{DeviceTokens, Events, Repo, Settle, StandInGitHub, Workloads, WorkloadLease}

  @repo "erinversfeldcodes/gazebolang"
  @cases Path.expand("../../../cases/runtime", __DIR__)
  @record @cases
          |> Path.join("RunRecord/valid/pushed-without-a-pull-request.json")
          |> File.read!()
          |> Jason.decode!()
  @ending @cases
          |> Path.join("Event/valid/finished-pushed-without-pull-request.json")
          |> File.read!()
          |> Jason.decode!()
  @written %{"pushedBranch" => @record["pushedBranch"]}
  @branch @written["pushedBranch"]["branch"]
  @list "repos/#{@repo}/pulls?state=all&head=erinversfeldcodes:#{@branch}&sort=created&direction=desc&per_page=100"
  @create "repos/#{@repo}/pulls"

  setup do
    gh = StandInGitHub.install_for_test("gate-lease")
    {:ok, record} = Workloads.create(workload())
    id = record.id
    {:ok, _} = Events.append(id, event(id, 1, started()))
    {:ok, _} = Events.append(id, event(id, 2, Map.take(@ending, ["finished"])))
    Workloads.keep_record(id, @written)

    StandInGitHub.respond(gh, @list, [])

    StandInGitHub.respond_write(gh, "POST", @create, %{
      "html_url" => "https://github.com/#{@repo}/pull/52",
      "number" => 52
    })

    {:ok, %{record: token}} = DeviceTokens.issue("erinversfeldcodes", "laptop")
    %{gh: gh, id: id, token: token}
  end

  defp hold(id, token, expires_at) do
    Repo.insert!(%WorkloadLease{
      workload_id: id,
      token_id: token.id,
      active: true,
      expires_at: expires_at
    })
  end

  defp lapsed, do: DateTime.add(DateTime.utc_now(), -60, :second)

  defp opened(gh), do: Enum.filter(StandInGitHub.writes(gh), &(elem(&1, 1) == @create))

  test "no pull request is opened while a lapsed lease is still held", %{
    gh: gh,
    id: id,
    token: token
  } do
    hold(id, token, lapsed())

    assert [] = Settle.open_pending()
    assert opened(gh) == []
    assert %{state: "pushed"} = Workloads.get(id)
  end

  test "no pull request is opened while a lease that has not lapsed is held", %{
    gh: gh,
    id: id,
    token: token
  } do
    hold(id, token, DateTime.add(DateTime.utc_now(), 60, :second))

    assert [] = Settle.open_pending()
    assert opened(gh) == []
  end

  test "the pull request is opened once the lease is let go", %{gh: gh, id: id, token: token} do
    hold(id, token, lapsed())
    assert [] = Settle.open_pending()

    Repo.update_all(from(l in WorkloadLease, where: l.workload_id == ^id), set: [active: false])

    assert [%{result: :ok}] = Settle.open_pending()
    assert [_] = opened(gh)
  end

  test "a workload whose lease is held is not listed for settling", %{id: id, token: token} do
    assert [%{result: :ok}] = Settle.open_pending()
    assert Enum.any?(Workloads.awaiting_settlement_listed(), &(&1.id == id))

    hold(id, token, lapsed())

    refute Enum.any?(Workloads.awaiting_settlement_listed(), &(&1.id == id))
  end

  test "opening one workload by name is refused while its lease is held", %{
    gh: gh,
    id: id,
    token: token
  } do
    hold(id, token, lapsed())

    assert :not_waiting = Settle.open_pushed(Workloads.get(id))
    assert opened(gh) == []
  end

  test "a settle asked for by name is refused while the lease is held", %{id: id, token: token} do
    assert [%{result: :ok}] = Settle.open_pending()
    hold(id, token, lapsed())

    assert :not_awaiting = Settle.one(Workloads.get(id))
  end
end
