defmodule ControlPlane.IntegrationAssemblyTest do
  @moduledoc """
  The end of an epic that is delivered on its integration branch: when every child has
  closed, one pull request carries the branch to the default branch, and the epic is judged only
  once that has merged, because only then is what the children built where the judgement looks.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Evaluations, Integration, PullRequest, StandInGitHub, Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @ref "v0.26.0"
  @skill "repos/erinversfeldcodes/athenaeum/contents/skills/ticket-completeness/SKILL.md?ref=#{@ref}"
  @listing "repos/#{@repo}/issues?state=open&per_page=100"
  @epic_issue "repos/#{@repo}/issues/20"
  @sub_issues "repos/#{@repo}/issues/20/sub_issues"
  @tip "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"

  setup do
    gh = StandInGitHub.install_for_test("assembly")

    Application.put_env(:control_plane, :settle,
      completeness: [@repo],
      integration: [@repo],
      athenaeum_ref: @ref
    )

    StandInGitHub.respond_text(gh, @skill, "the ticket-completeness skill")

    # The work beneath the epic was approved by a person, and ended.
    {:ok, child} =
      workload()
      |> put_in(["ticket", "number"], "12")
      |> Workloads.create()

    StandInGitHub.respond(gh, @epic_issue, %{"number" => 20, "state" => "open"})

    StandInGitHub.respond(gh, @sub_issues, [
      %{"number" => 12, "state" => "closed", "closed_at" => "2026-11-20T10:00:00Z"},
      %{"number" => 13, "state" => "closed", "closed_at" => "2026-11-19T10:00:00Z"}
    ])

    StandInGitHub.heph_prints(
      gh,
      workload()
      |> put_in(["ticket", "number"], "20")
      |> put_in(["ticket", "title"], "Make the thing")
      |> put_in(["repository", "baseCommit"], @tip)
    )

    %{gh: gh, child: child}
  end

  defp epic_is(gh, labels \\ [], summary \\ %{"total" => 2, "completed" => 2}) do
    StandInGitHub.respond(gh, @listing, [
      %{
        "number" => 20,
        "state" => "open",
        "sub_issues_summary" => summary,
        "labels" => for(name <- labels, do: %{"name" => name})
      }
    ])
  end

  defp of_the_epic, do: Workloads.for_ticket(@repo, 20)
  defp assemblies, do: Enum.filter(of_the_epic(), &is_binary(&1.assembly_branch))

  defp judgements,
    do: Enum.filter(of_the_epic(), &is_map(&1.workload["completeness"]))

  test "an epic whose children have all closed is carried to the default branch by one pull request, and is not yet judged",
       %{gh: gh, child: child} do
    epic_is(gh)

    assert [{:assembled, id}] = Evaluations.epics()

    assert [assembly] = assemblies()
    assert assembly.id == id
    assert assembly.state == "pushed", "it waits for the pull request to be opened"

    assert assembly.record["pushedBranch"]["branch"] == "epic/20"
    assert assembly.record["pushedBranch"]["title"] == "Epic #20: Make the thing"
    assert assembly.record["pushedBranch"]["body"] =~ "#20"
    assert assembly.workload["approval"] == child.workload["approval"]
    assert assembly.workload["repository"]["baseBranch"] == "main"

    assert judgements() == [], "what the children built is not on the default branch yet"
  end

  test "the pull request is opened from the epic's branch to the default branch, by what opens any other",
       %{gh: gh} do
    epic_is(gh)
    assert [{:assembled, id}] = Evaluations.epics()

    owner = @repo |> String.split("/") |> hd()

    StandInGitHub.respond(
      gh,
      "repos/#{@repo}/pulls?state=all&head=#{owner}:epic/20&sort=created&direction=desc&per_page=100",
      []
    )

    StandInGitHub.respond_write(gh, "POST", "repos/#{@repo}/pulls", %{
      "html_url" => "https://github.com/#{@repo}/pull/91",
      "number" => 91
    })

    assert [%{workload_id: ^id, result: :ok}] = ControlPlane.Settle.open_pending()

    assert [{"POST", _, fields} | _] = StandInGitHub.writes(gh)
    assert "head=epic/20" in fields
    assert "base=main" in fields
    assert "title=Epic #20: Make the thing" in fields

    opened = Workloads.get(id)
    assert opened.state == "completed"
    assert opened.record["pullRequest"]["number"] == 91
    assert opened.assembly_branch == "epic/20"
  end

  test "a repository that chose the branch but not the judging still carries the epic to the default branch",
       %{gh: gh} do
    Application.put_env(:control_plane, :settle, integration: [@repo], athenaeum_ref: @ref)
    epic_is(gh)

    assert [{:assembled, _}] = Evaluations.epics()
    assert length(assemblies()) == 1
  end

  test "a ticket closing, told by the webhook, does not get its integrated epic judged before it is delivered",
       %{gh: gh} do
    epic_is(gh)

    parent = %ControlPlane.Ticket{
      key: 20,
      state: :open,
      labels: [],
      progress: %{completed: 2, total: 2}
    }

    assert [{:assembled, _}] = Evaluations.roll_up_parent(@repo, parent)
    assert judgements() == [], "the work is only on the branch: nothing to judge yet"
    assert length(assemblies()) == 1
  end

  test "the delivery workload is never queued where a worker could claim it, and a failure leaves nothing",
       %{child: child} do
    built =
      workload(Ecto.UUID.generate())
      |> put_in(["ticket", "number"], "20")
      |> put_in(["approval"], child.workload["approval"])

    assert {:ok, record} =
             Workloads.create_assembly(built, "epic/20", "Epic #20: x", "body")

    assert record.state == "pushed"
    assert record.assembly_branch == "epic/20"

    refute Map.has_key?(record.record, "assembly"),
           "the record holds only what the run record contract names"

    # The same id again is refused whole: no second row, and the first is untouched.
    assert {:error, :already_exists} =
             Workloads.create_assembly(built, "epic/20", "Epic #20: x", "body")

    assert Workloads.get(record.id).state == "pushed"
  end

  test "a second delivery of one epic is refused by the database, and is told as skipped", %{
    gh: gh,
    child: child
  } do
    epic_is(gh)
    assert [{:assembled, first}] = Evaluations.epics()

    # What the second pass builds is another workload, with an id of its own.
    StandInGitHub.heph_prints(
      gh,
      workload(Ecto.UUID.generate())
      |> put_in(["ticket", "number"], "20")
      |> put_in(["repository", "baseCommit"], @tip)
    )

    approval = %{
      login: child.workload["approval"]["approvedBy"],
      text: child.workload["approval"]["approvedAt"]
    }

    assert {:skipped, :already_assembled} =
             Integration.assemble(@repo, 20, [%{key: 12}], approval)

    assert [only] = assemblies()
    assert only.id == first
  end

  test "an epic with both labels is delivered per child: the choice not to wins", %{gh: gh} do
    epic_is(gh, ["heph:integration", "heph:per-child"])

    assert [{:started, _}] = Evaluations.epics()
    assert assemblies() == []

    assert Integration.integrated?(@repo, ["heph:per-child", "heph:integration"]) == false
    assert Integration.integrated?(@repo, ["heph:integration", "heph:per-child"]) == false
  end

  test "an epic with both labels is delivered per child in a repository that did not choose it either",
       %{gh: gh} do
    Application.put_env(:control_plane, :settle, completeness: [@repo], athenaeum_ref: @ref)
    epic_is(gh, ["heph:integration", "heph:per-child"])

    assert [{:started, _}] = Evaluations.epics()
    assert assemblies() == []
  end

  test "an epic that says per-child by its label is judged as before, and assembles nothing", %{
    gh: gh
  } do
    epic_is(gh, ["heph:per-child"])

    assert [{:started, _}] = Evaluations.epics()
    assert assemblies() == []
  end

  test "a repository that did not choose it, and an epic that did not, assemble nothing", %{
    gh: gh
  } do
    Application.put_env(:control_plane, :settle, completeness: [@repo], athenaeum_ref: @ref)
    epic_is(gh)

    assert [{:started, _}] = Evaluations.epics()
    assert assemblies() == []
  end

  test "an epic whose label chooses it assembles, in a repository that did not", %{gh: gh} do
    Application.put_env(:control_plane, :settle, completeness: [@repo], athenaeum_ref: @ref)
    epic_is(gh, ["heph:integration"])

    assert [{:assembled, _}] = Evaluations.epics()
  end

  test "an epic with a child still open assembles nothing", %{gh: gh} do
    epic_is(gh, [], %{"total" => 2, "completed" => 1})

    assert Evaluations.epics() == []
    assert assemblies() == []
  end

  test "a second pass while the pull request is not settled opens no second", %{gh: gh} do
    epic_is(gh)

    assert [{:assembled, _}] = Evaluations.epics()
    assert Evaluations.epics() == []
    assert length(assemblies()) == 1
    assert judgements() == []
  end

  test "the stage of a delivery is read from the workload that carries the epic's branch, and no other",
       %{gh: gh} do
    assert Integration.stage(@repo, 20) == :assemble

    {:ok, _} =
      workload(Ecto.UUID.generate())
      |> put_in(["ticket", "number"], "20")
      |> Workloads.create()

    assert Integration.stage(@repo, 20) == :assemble,
           "an ordinary run of the epic's own ticket is not its delivery"

    epic_is(gh)
    assert [{:assembled, _}] = Evaluations.epics()
    assert Integration.stage(@repo, 20) == :wait, "the pull request is not yet settled"
  end

  test "a delivery that failed before its pull request was opened is waited on, not made again",
       %{gh: gh} do
    epic_is(gh)
    assert [{:assembled, id}] = Evaluations.epics()

    Repo.update_all(from(w in Workload, where: w.id == ^id), set: [state: "failed"])

    assert Integration.stage(@repo, 20) == :wait
    assert Evaluations.epics() == []
    assert length(assemblies()) == 1
  end

  describe "once the pull request has ended" do
    setup %{gh: gh} do
      epic_is(gh)
      [{:assembled, id}] = Evaluations.epics()

      # What is built for the judgement is a workload of its own.
      StandInGitHub.heph_prints(
        gh,
        workload(Ecto.UUID.generate())
        |> put_in(["ticket", "number"], "20")
        |> put_in(["repository", "baseCommit"], @tip)
      )

      opened = fn state ->
        Repo.update_all(from(w in Workload, where: w.id == ^id),
          set: [
            state: "completed",
            settled_at: DateTime.utc_now(),
            record: %{
              "pullRequest" => %{
                "number" => 91,
                "url" => "https://github.com/#{@repo}/pull/91",
                "headBranch" => "epic/20"
              }
            }
          ]
        )

        Repo.insert!(
          %PullRequest{
            repository: @repo,
            number: 91,
            url: "https://github.com/#{@repo}/pull/91",
            state: state,
            checks: "passing",
            head_sha: @tip,
            changed_at: DateTime.utc_now(),
            refreshed_at: DateTime.utc_now()
          },
          on_conflict: :replace_all,
          conflict_target: [:repository, :number]
        )
      end

      %{opened: opened}
    end

    test "merged, the epic is judged", %{opened: opened} do
      opened.("merged")
      assert Integration.stage(@repo, 20) == :judge

      assert [{:started, _}] = Evaluations.epics()
      assert length(judgements()) == 1
    end

    test "merged, in a repository that chose the branch and not the judging, nothing is judged",
         %{opened: opened} do
      Application.put_env(:control_plane, :settle, integration: [@repo], athenaeum_ref: @ref)
      opened.("merged")
      assert Integration.stage(@repo, 20) == :judge

      assert Evaluations.epics() == [{:skipped, :not_enabled}]
      assert judgements() == []
    end

    test "closed without merging, nothing is done: a person decided", %{opened: opened} do
      opened.("closed")
      assert Integration.stage(@repo, 20) == :stopped

      assert Evaluations.epics() == []
      assert judgements() == []
      assert length(assemblies()) == 1, "no second pull request is opened by itself"
    end
  end
end
