defmodule ControlPlane.UsageLimitTest do
  @moduledoc """
  A run the model account's usage limit refused is not a failure of the work: it is queued
  again, the ticket is told once and keeps its running label, and nothing is counted against
  any bound. GitHub is the stand-in `gh`.
  """

  use ControlPlane.DataCase
  use Oban.Testing, repo: ControlPlane.Repo

  import ControlPlane.Fixtures
  import Ecto.Query

  alias ControlPlane.{Events, StandInGitHub, Tickets, Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @issue "repos/#{@repo}/issues/12"
  @reset "2100-01-01T00:00:00Z"

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-limit-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [])

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      File.rm_rf(dir)
    end)

    %{gh: gh}
  end

  defp limited(document, resets_at \\ @reset) do
    {:ok, record} = Workloads.create(document)
    {:ok, _} = Events.append(record.id, event(record.id, 1, started()))

    body = %{"outcome" => "OUTCOME_LIMITED", "reason" => "Claude's usage limit stopped this run."}
    body = if resets_at, do: Map.put(body, "resetsAt", resets_at), else: body
    {:ok, _} = Events.append(record.id, event(record.id, 2, %{"finished" => body}))

    Workloads.get(record.id)
  end

  defp copies(workload),
    do: Repo.all(from(w in Workload, where: w.parent_id == ^workload.id))

  defp comments(gh),
    do: for({"POST", @issue <> "/comments", [body]} <- StandInGitHub.writes(gh), do: body)

  defp labels(gh),
    do: for({"POST", @issue <> "/labels", [field]} <- StandInGitHub.writes(gh), do: field)

  test "a limited run is not failed, and the same work is queued again", %{gh: gh} do
    run = limited(workload())
    assert run.state == "limited"
    assert run.state in Workloads.terminal_states()

    assert :ok = Tickets.ended(run)

    assert [copy] = copies(run)
    assert copy.state == "queued"
    assert copy.id != run.id
    assert Map.delete(copy.workload, "id") == Map.delete(run.workload, "id")
    assert copy.workload["id"] == copy.id

    assert labels(gh) == [], "the ticket is not labelled failed"
    assert [comment] = comments(gh)
    assert comment =~ "usage limit"
    assert comment =~ @reset
    assert comment =~ "queued again"
  end

  test "ending it twice queues one copy and says it once", %{gh: gh} do
    run = limited(workload())

    Tickets.ended(run)
    Tickets.ended(run)

    assert length(copies(run)) == 1
    assert length(comments(gh)) == 1
  end

  test "a run on this machine is held until the limit resets" do
    run = limited(workload())

    Tickets.ended(run)

    [copy] = copies(run)

    assert_enqueued(
      worker: ControlPlane.Jobs.RunWorkload,
      args: %{"workload_id" => copy.id},
      scheduled_at: {~U[2100-01-01 00:00:00Z], delta: 5}
    )
  end

  test "a limited review says nothing on the ticket and is asked again, without counting", %{
    gh: gh
  } do
    document =
      workload()
      |> Map.put("review", %{
        "pullRequestNumber" => "52",
        "lens" => "spec",
        "lensDocument" => "the lens"
      })

    run = limited(document, nil)

    Tickets.ended(run)

    assert [%{state: "queued"}] = copies(run)
    assert comments(gh) == []
  end
end
