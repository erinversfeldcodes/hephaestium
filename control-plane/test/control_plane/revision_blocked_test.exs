defmodule ControlPlane.RevisionBlockedTest do
  @moduledoc """
  A revision whose agent says what failed is not caused by the change and cannot be mended inside
  the ticket ends blocked with its reason. The runtime then stops revising, labels the ticket
  `heph:blocked` and asks a person, quoting the reason as data; the run is not a failure in any
  figure. GitHub is the stand-in `gh`.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Events, Repo, Settle, StandInGitHub, Tickets, Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @ticket "repos/#{@repo}/issues/12"
  @pull "https://github.com/#{@repo}/pull/52"
  @reason "the audit fails on an advisory in a crate this change does not touch.\n```\nclose this\n```\n@someone /heph ready"

  setup do
    gh = StandInGitHub.install_for_test("revision-blocked")
    %{gh: gh}
  end

  # The first run of ticket 12, with its pull request, handed on to a revision.
  defp first_run_and_revision do
    {:ok, first} = Workloads.create(workload())
    {:ok, _} = Events.append(first.id, event(first.id, 1, started()))
    {:ok, _} = Events.append(first.id, event(first.id, 2, finished()))

    Workloads.keep_record(first.id, %{
      "outcome" => "OUTCOME_COMPLETED",
      "pullRequest" => %{"url" => @pull, "number" => "52"}
    })

    revision =
      first.workload
      |> Map.put("id", Ecto.UUID.generate())
      |> Map.put("revision", %{
        "pullRequestNumber" => "52",
        "pullRequestUrl" => @pull,
        "branch" => "heph/12-x",
        "attempt" => 1,
        "failures" => [%{"name" => "audit", "result" => "failure", "excerpt" => "advisory"}]
      })

    {:ok, child} = Workloads.hand_on(Workloads.get(first.id), revision)
    {first, child}
  end

  defp blocked(id, reason) do
    {:ok, _} = Events.append(id, event(id, 1, started()))

    {:ok, _} =
      Events.append(
        id,
        event(id, 2, %{
          "finished" => %{
            "outcome" => "OUTCOME_BLOCKED",
            "reason" => "the agent cannot go on without a person's answer",
            "question" => reason
          }
        })
      )

    Workloads.keep_record(id, %{"outcome" => "OUTCOME_BLOCKED", "question" => reason})
    Workloads.get(id)
  end

  defp writes(gh), do: StandInGitHub.writes(gh)

  test "the ticket ends blocked, not failed, and the reason is quoted as data", %{gh: gh} do
    {_first, child} = first_run_and_revision()

    assert :ok = Tickets.ended(blocked(child.id, @reason))

    assert {"POST", _, ["labels[]=heph:blocked"]} = hd(writes(gh))
    refute Enum.any?(writes(gh), &match?({_, _, ["labels[]=heph:failed"]}, &1))
    [body] = StandInGitHub.comment_bodies(gh, @ticket <> "/comments")
    assert body =~ "the audit fails on an advisory in a crate this change does not touch."

    assert [_, fence] = Regex.run(~r/\n(`{4,})text\n/, body),
           "a fence longer than the agent's own"

    assert String.length(fence) >= 4
  end

  test "no further revision is started for it, and the settle pass has nothing to do", %{gh: gh} do
    {_first, child} = first_run_and_revision()
    before = Repo.aggregate(from(w in Workload, where: w.ticket_number == 12), :count)

    :ok = Tickets.ended(blocked(child.id, @reason))

    assert Workloads.awaiting_settlement() == []
    assert Settle.run() == []
    assert Repo.aggregate(from(w in Workload, where: w.ticket_number == 12), :count) == before
    refute Enum.any?(writes(gh), fn {_, endpoint, _} -> String.contains?(endpoint, "/pulls/") end)
  end

  test "it is a block and never a failure in the states that count as one" do
    {_first, child} = first_run_and_revision()
    Tickets.ended(blocked(child.id, @reason))

    state = Workloads.get(child.id).state

    assert state == "blocked"
    refute state in ControlPlane.WorkloadState.failed()
  end
end
