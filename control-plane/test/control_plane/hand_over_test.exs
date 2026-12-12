defmodule ControlPlane.HandOverTest do
  @moduledoc """
  A pull request that settle hands to a person is a ticket that needs them: the board and the
  ticket's page say so, what was asked is kept on the workload with the person's answer, and
  an answer that says the explanation is wrong makes the next settle pass revise the checks it
  would otherwise have handed over, with the person's reason in the revision's instructions.
  GitHub is a stand-in: this proves the control plane's logic against the shapes GitHub
  gives, not that GitHub gives them.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.Api.Read
  alias ControlPlane.{Events, Repo, Settle, StandInGitHub, Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @issue "repos/#{@repo}/issues/12"
  @pr_url "https://github.com/#{@repo}/pull/52"
  @sha "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"
  @pull "repos/#{@repo}/pulls/52"
  @rules "repos/#{@repo}/rules/branches/main"
  @runs "repos/#{@repo}/commits/#{@sha}/check-runs?per_page=100"
  @branch "heph/12-an-earlier-title-of-the-ticket"
  @oom "[ 1202.5] Out of memory: Killed process 4021 (node) total-vm:1982512kB\n"

  setup do
    gh = StandInGitHub.install_for_test("hand-over")

    {:ok, record} = Workloads.create(workload())
    id = record.id
    {:ok, _} = Events.append(id, event(id, 1, started()))
    {:ok, _} = Events.append(id, event(id, 2, finished("OUTCOME_COMPLETED", "")))

    Workloads.keep_record(id, %{
      "outcome" => "OUTCOME_COMPLETED",
      "pullRequest" => %{"url" => @pr_url, "headBranch" => @branch}
    })

    previous = Application.get_env(:control_plane, :settle)
    watched = Application.get_env(:control_plane, :intake)

    on_exit(fn ->
      Application.put_env(:control_plane, :settle, previous)
      Application.put_env(:control_plane, :intake, watched)
    end)

    Application.put_env(:control_plane, :settle, revisions: 2)
    Application.put_env(:control_plane, :intake, Keyword.put(watched, :repositories, [@repo]))

    StandInGitHub.respond(gh, @pull, pull())
    StandInGitHub.respond(gh, @rules, [required(["ci"])])

    StandInGitHub.respond(
      gh,
      @runs,
      runs([run(1, "ci", "completed", "success"), run(31, "preview", "completed", "failure")])
    )

    StandInGitHub.respond_text(gh, "repos/#{@repo}/actions/jobs/31/logs", @oom)
    open_pull_request()
    %{gh: gh, id: id}
  end

  defp pull,
    do: %{
      "state" => "open",
      "merged" => false,
      "head" => %{"sha" => @sha, "ref" => @branch, "repo" => %{"full_name" => @repo}},
      "base" => %{"ref" => "main"}
    }

  defp required(contexts),
    do: %{
      "type" => "required_status_checks",
      "parameters" => %{"required_status_checks" => Enum.map(contexts, &%{"context" => &1})}
    }

  defp run(id, name, status, conclusion),
    do: %{"id" => id, "name" => name, "status" => status, "conclusion" => conclusion}

  defp runs(list), do: %{"total_count" => length(list), "check_runs" => list}

  defp comments(gh), do: StandInGitHub.comment_bodies(gh, @issue <> "/comments")

  defp result(id), do: Enum.find(Settle.run(), &(&1.workload_id == id)).result

  defp open_pull_request(state \\ "open") do
    now = DateTime.utc_now()

    Repo.query!("DELETE FROM pull_requests WHERE repository = $1 AND number = 52", [@repo])

    Repo.query!(
      """
      INSERT INTO pull_requests (repository, number, url, state, checks, head_sha, changed_at, refreshed_at)
      VALUES ($1, 52, $2, $3, 'failing', $4, $5, $5)
      """,
      [@repo, @pr_url, state, @sha, now]
    )
  end

  # What settle writes when it hands a pull request over, planted without settle.
  defp plant(id, extra \\ %{}) do
    {1, _} =
      Repo.update_all(from(w in Workload, where: w.id == ^id),
        set: [
          settled_at: DateTime.utc_now(),
          hand_over:
            Map.merge(
              %{"names" => ["preview"], "text" => "It was not revised.", "answer" => nil},
              extra
            )
        ]
      )
  end

  defp needs, do: Read.Tickets.ticket(@repo, 12).needs

  defp board_needs do
    Enum.find(Read.Tickets.tickets(10, 0), &(&1.number == 12)).needs
  end

  describe "a pull request handed to a person is a ticket that needs them" do
    test "the ticket and the board say what was handed over, and are never read as shipped", %{
      id: id
    } do
      plant(id)

      expected = %{
        kind: "hand_over",
        text: "It was not revised.",
        checks: ["preview"],
        answer: nil
      }

      assert needs() == expected
      assert board_needs() == expected
    end

    test "settle records the hand-over it writes, and its comment names the dashboard", %{
      gh: gh,
      id: id
    } do
      assert {:blocked, ["preview"], text} = result(id)

      assert %{"names" => ["preview"], "text" => ^text, "answer" => nil} =
               Workloads.get(id).hand_over

      assert [comment] = comments(gh)
      assert comment =~ "dashboard"
      assert comment =~ "wrong"

      assert %{kind: "hand_over", checks: ["preview"], text: ^text} = needs()
      assert %{kind: "hand_over"} = board_needs()
    end

    test "a confirmed hand-over stays with the person, with who confirmed it", %{id: id} do
      plant(id, %{"answer" => "confirm", "by" => "octocat", "at" => "2026-12-12T09:00:00Z"})

      assert %{kind: "hand_over", answer: %{answer: "confirm", by: "octocat", reason: nil}} =
               needs()
    end

    test "planted: a pull request that merged or closed needs nothing, and a settled run that handed nothing over needs nothing",
         %{id: id} do
      plant(id)
      open_pull_request("merged")
      assert needs() == nil
      open_pull_request("closed")
      assert needs() == nil

      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [hand_over: nil])
      open_pull_request()
      assert needs() == nil
    end

    test "a ticket approved again is no longer waiting on the answer", %{id: id} do
      plant(id)
      assert %{kind: "hand_over"} = needs()

      :ok = Workloads.resume(Workloads.get(id), DateTime.utc_now(), %{})
      assert needs() == nil
    end
  end

  describe "an answer that says the explanation is wrong" do
    test "makes settle revise the checks, with the person's reason in what the run is told", %{
      id: id
    } do
      assert {:blocked, ["preview"], _} = result(id)

      :ok =
        Workloads.answer_hand_over(id, %{
          "answer" => "wrong",
          "reason" => "The job is small; the memory is not the cause.",
          "by" => "octocat",
          "at" => "2026-12-12T09:00:00Z"
        })

      assert Workloads.get(id).settled_at == nil
      assert needs() == nil

      assert result(id) == {:revising, 1}

      revision = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == id))

      assert [%{"name" => "preview", "excerpt" => excerpt}] =
               revision.workload["revision"]["failures"]

      assert excerpt =~ "The job is small; the memory is not the cause."
      assert excerpt =~ "octocat"
      assert excerpt =~ "Out of memory"
    end

    test "planted: without it the same checks are handed over again", %{id: id} do
      assert {:blocked, ["preview"], _} = result(id)
      Workloads.unsettle(id)
      assert {:blocked, ["preview"], _} = result(id)
    end
  end
end
