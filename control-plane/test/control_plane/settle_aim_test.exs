defmodule ControlPlane.SettleAimTest do
  @moduledoc """
  A ticket's measurable aim, checked at settle against the figure the pull request's own check
  printed and the figure the base's last run of the same check printed. Stand-ins for the code
  host: the figures are the gazebolang preview's, `Peak VmRSS: N kB`.
  """
  use ControlPlane.DataCase

  import Ecto.Query, only: [from: 2]

  import ControlPlane.Fixtures

  alias ControlPlane.{Events, Settle, StandInGitHub, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @pr_url "https://github.com/#{@repo}/pull/52"
  @sha "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"
  @pull "repos/#{@repo}/pulls/52"
  @rules "repos/#{@repo}/rules/branches/main"
  @runs "repos/#{@repo}/commits/#{@sha}/check-runs?per_page=100"
  @base_runs "repos/#{@repo}/commits/main/check-runs?per_page=100"
  @pull_comments "repos/#{@repo}/issues/52/comments"
  @head_log "repos/#{@repo}/actions/jobs/31/logs"
  @base_log "repos/#{@repo}/actions/jobs/90/logs"
  @job "E2E suite against preview"
  @branch "heph/12-an-earlier-title-of-the-ticket"

  @aim """
  ## Aim

  - Figure: the preview's peak resident memory (kB)
  - Direction: down
  - Read from: check `#{@job}`
  - Pattern: `Peak VmRSS: (?<figure>[0-9.,]+) kB`
  - Margin: 5000
  """

  setup do
    previous = Application.get_env(:control_plane, :settle)
    on_exit(fn -> Application.put_env(:control_plane, :settle, previous) end)
    Application.put_env(:control_plane, :settle, revisions: 2, reruns: 0)

    gh = StandInGitHub.install_for_test("settle-aim")
    %{gh: gh}
  end

  # A settled-ready workload for a ticket whose text is `body`, on an open green pull request.
  defp start(gh, body) do
    ticket = Map.put(workload()["ticket"], "body", body)
    {:ok, record} = Workloads.create(Map.put(workload(), "ticket", ticket))
    id = record.id
    {:ok, _} = Events.append(id, event(id, 1, started()))
    {:ok, _} = Events.append(id, event(id, 2, finished("OUTCOME_COMPLETED", "")))

    Workloads.keep_record(id, %{
      "outcome" => "OUTCOME_COMPLETED",
      "pullRequest" => %{"url" => @pr_url, "headBranch" => @branch}
    })

    StandInGitHub.respond(gh, @pull, %{
      "state" => "open",
      "merged" => false,
      "head" => %{"sha" => @sha, "ref" => @branch, "repo" => %{"full_name" => @repo}},
      "base" => %{"ref" => "main"}
    })

    StandInGitHub.respond(gh, @rules, [
      %{
        "type" => "required_status_checks",
        "parameters" => %{"required_status_checks" => [%{"context" => "ci"}]}
      }
    ])

    StandInGitHub.respond(gh, @runs, runs([run(1, "ci", "success"), run(31, @job, "success")]))

    StandInGitHub.respond(
      gh,
      @base_runs,
      runs([run(1, "ci", "success"), run(90, @job, "success")])
    )

    id
  end

  defp run(id, name, conclusion),
    do: %{"id" => id, "name" => name, "status" => "completed", "conclusion" => conclusion}

  defp runs(list), do: %{"total_count" => length(list), "check_runs" => list}

  defp report(rss),
    do:
      "2026-12-12T01:55:19.2784Z ### Preview `web` memory during the E2E run\n" <>
        "2026-12-12T01:55:19.2806Z - Peak VmRSS: #{rss} kB (x MB)\n" <>
        "2026-12-12T01:55:19.2808Z - No reboot seen.\n"

  defp figures(gh, before, now) do
    StandInGitHub.respond_text(gh, @base_log, report(before))
    StandInGitHub.respond_text(gh, @head_log, report(now))
  end

  defp result(id), do: Enum.find(Settle.run(), &(&1.workload_id == id)).result
  defp said(gh), do: StandInGitHub.comment_bodies(gh, @pull_comments)
  defp aims(id), do: Workloads.get(id).aims

  describe "a ticket with an aim, on a pull request whose checks have run" do
    test "a figure that improves is recorded as moved, once", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 399_000, 350_000)

      assert result(id) == :done
      assert [comment] = said(gh)
      assert comment =~ "moved as intended"
      assert comment =~ "399000 before, 350000 after"
      assert %{@sha => %{"state" => "moved"}} = aims(id)

      # The same head is not said twice.
      Settle.run()
      assert length(said(gh)) == 1
    end

    test "a figure that does not move is recorded as such, and is not met", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 399_000, 403_500)

      assert result(id) == :done
      assert [comment] = said(gh)
      assert comment =~ "did not move"
      assert comment =~ "403500 after"
      refute comment =~ "moved as intended"
      assert %{@sha => %{"state" => "did_not_move"}} = aims(id)
    end

    test "planted: an unchanged figure reported as met fails this test", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 403_500, 403_500)

      Settle.run()

      assert %{@sha => %{"state" => state}} = aims(id)
      refute state == "moved"
      assert state == "did_not_move"
      refute Enum.any?(said(gh), &(&1 =~ "moved as intended"))
    end

    test "a figure that does not move does not block the merge", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 399_000, 399_000)

      assert result(id) == :done
      assert StandInGitHub.labels_added(gh, "repos/#{@repo}/issues/12") == ["labels[]=heph:done"]
    end

    test "a check whose log cannot be read is said plainly and is never met", %{gh: gh} do
      id = start(gh, @aim)
      StandInGitHub.respond_text(gh, @base_log, report(399_000))
      StandInGitHub.fail(gh, @head_log, "gh: HTTP 410 gone")

      assert result(id) == :done
      assert [comment] = said(gh)
      assert comment =~ "could not be read"
      refute comment =~ "moved as intended"
      assert %{@sha => %{"state" => "unreadable"}} = aims(id)
    end

    test "a check that printed no figure could not be read", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 399_000, 399_000)
      StandInGitHub.respond_text(gh, @head_log, "the suite passed\n")

      Settle.run()

      assert [comment] = said(gh)
      assert comment =~ "could not be read"
      assert comment =~ "nothing it printed matches the pattern"
      assert %{@sha => %{"state" => "unreadable"}} = aims(id)
    end

    test "a base that cannot be read leaves a change in direction unreadable", %{gh: gh} do
      id = start(gh, @aim)
      StandInGitHub.fail(gh, @base_runs, "gh: HTTP 500")
      StandInGitHub.respond_text(gh, @head_log, report(350_000))

      Settle.run()

      assert [comment] = said(gh)
      assert comment =~ "could not be read"
      assert comment =~ "before the change"
      assert %{@sha => %{"state" => "unreadable"}} = aims(id)
    end

    test "a limit is judged on the figure after alone", %{gh: gh} do
      body = String.replace(@aim, "Direction: down", "Direction: at most 400000")
      id = start(gh, body)
      StandInGitHub.fail(gh, @base_runs, "gh: HTTP 500")
      StandInGitHub.respond_text(gh, @head_log, report(350_000))

      Settle.run()

      assert [comment] = said(gh)
      assert comment =~ "moved as intended"
      assert %{@sha => %{"state" => "moved"}} = aims(id)
    end

    test "the check is not on the pull request: said, not met", %{gh: gh} do
      id = start(gh, @aim)
      StandInGitHub.respond(gh, @runs, runs([run(1, "ci", "success")]))

      Settle.run()

      assert [comment] = said(gh)
      assert comment =~ "could not be read"
      assert comment =~ "no run of the check"
      assert %{@sha => %{"state" => "unreadable"}} = aims(id)
    end

    test "a check still running is waited for: nothing is said yet", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 399_000, 350_000)

      StandInGitHub.respond(
        gh,
        @runs,
        runs([
          run(1, "ci", "success"),
          %{"id" => 31, "name" => @job, "status" => "in_progress", "conclusion" => nil}
        ])
      )

      Settle.run()

      assert said(gh) == []
      assert aims(id) == %{}
    end

    test "a file of the repository is read at the base and at the head", %{gh: gh} do
      body =
        """
        ## Aim
        - Direction: down
        - Read from: file `reports/size.txt`
        - Pattern: `bytes=(?<figure>\\d+)`
        """

      id = start(gh, body)

      StandInGitHub.respond_text(
        gh,
        "repos/#{@repo}/contents/reports/size.txt?ref=main",
        "bytes=900"
      )

      StandInGitHub.respond_text(
        gh,
        "repos/#{@repo}/contents/reports/size.txt?ref=#{@sha}",
        "bytes=700"
      )

      Settle.run()

      assert [comment] = said(gh)
      assert comment =~ "moved as intended"
      assert %{@sha => %{"state" => "moved"}} = aims(id)
    end

    test "an aim that cannot be used is said with what is wrong, never read as met", %{gh: gh} do
      id = start(gh, String.replace(@aim, "Direction: down", "Direction: sideways"))

      Settle.run()

      assert [comment] = said(gh)
      assert comment =~ "could not be read"
      assert comment =~ "is not down, up"
      assert %{@sha => %{"state" => "unreadable"}} = aims(id)
    end
  end

  describe "a ticket with no aim" do
    test "is unchanged: nothing is said and nothing is kept", %{gh: gh} do
      id = start(gh, "## Do\n\nChange it.\n")
      figures(gh, 399_000, 403_500)

      assert result(id) == :done
      assert said(gh) == []
      assert aims(id) == %{}
    end
  end

  describe "handed to the run" do
    test "a figure that did not move is a finding in the next revision", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 399_000, 403_500)
      StandInGitHub.respond(gh, @runs, runs([run(1, "ci", "failure"), run(31, @job, "success")]))

      StandInGitHub.respond_text(
        gh,
        "repos/#{@repo}/actions/jobs/1/logs",
        "FAILED: spec\n"
      )

      assert result(id) == {:revising, 1}

      revision = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == id))
      failures = revision.workload["revision"]["failures"]
      assert [%{"name" => "ci"}, finding] = failures
      assert finding["name"] =~ "aim"
      assert finding["result"] == "did_not_move"
      assert finding["excerpt"] =~ "The aim is not met"
      assert finding["excerpt"] =~ "403500 after"
    end

    test "a figure that moved is not handed to the run", %{gh: gh} do
      id = start(gh, @aim)
      figures(gh, 399_000, 350_000)
      StandInGitHub.respond(gh, @runs, runs([run(1, "ci", "failure"), run(31, @job, "success")]))
      StandInGitHub.respond_text(gh, "repos/#{@repo}/actions/jobs/1/logs", "FAILED: spec\n")

      assert result(id) == {:revising, 1}
      revision = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == id))
      assert [%{"name" => "ci"}] = revision.workload["revision"]["failures"]
    end
  end

  describe "how many heads the figure has not moved on" do
    # A chain of workloads on one pull request, the first and then one revision of each, each
    # with the heads on which the aim did not move.
    defp chain_with(gh, heads) do
      first = start(gh, @aim)
      original = Workloads.get(first)

      Enum.reduce(Enum.with_index(heads), {first, nil}, fn {head, index}, {parent, _} ->
        id =
          if index == 0 do
            first
          else
            {:ok, child} =
              original.workload
              |> Map.put("id", Ecto.UUID.generate())
              |> Workloads.create(parent: parent)

            child.id
          end

        ControlPlane.Repo.update_all(
          from(w in ControlPlane.Workload, where: w.id == ^id),
          set: [aims: %{head => %{"state" => "did_not_move", "text" => "The aim is not met."}}]
        )

        {id, head}
      end)
    end

    test "the first head is told to measure and change approach, not to stop", %{gh: gh} do
      {id, head} = chain_with(gh, ["aaa1"])

      [finding] = ControlPlane.AimCheck.findings(id, head)

      assert finding["excerpt"] =~ "change the approach"
      refute finding["excerpt"] =~ "Make no further change"
    end

    test "after two changes of approach with the figure still not moved, the run is told to end blocked",
         %{gh: gh} do
      {id, head} = chain_with(gh, ["aaa1", "bbb2", "ccc3"])

      [finding] = ControlPlane.AimCheck.findings(id, head)

      assert finding["excerpt"] =~ "has not moved on 3 heads"
      assert finding["excerpt"] =~ "end blocked"
      assert finding["excerpt"] =~ "the figures before and after"
    end

    test "a head where it did move is not counted", %{gh: gh} do
      {id, head} = chain_with(gh, ["aaa1", "bbb2"])

      ControlPlane.Repo.update_all(
        from(w in ControlPlane.Workload, where: w.id == ^Workloads.get(id).parent_id),
        set: [aims: %{"aaa1" => %{"state" => "moved", "text" => "moved"}}]
      )

      [finding] = ControlPlane.AimCheck.findings(id, head)

      refute finding["excerpt"] =~ "has not moved on"
    end
  end
end
