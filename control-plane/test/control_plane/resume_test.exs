defmodule ControlPlane.ResumeTest do
  @moduledoc """
  Re-approving a ticket whose pull request is open resumes that pull request, instead of
  starting a workload that cannot deliver (#131). The re-approval is also the maintainer's
  authorisation to spend again on it.
  """

  use ControlPlane.DataCase
  use Oban.Testing, repo: ControlPlane.Repo

  import Ecto.Query

  import ControlPlane.Fixtures

  alias ControlPlane.Jobs.RunWorkload
  alias ControlPlane.{Events, Settle, StandInGitHub, Workloads}
  alias ControlPlane.Intake, as: Run

  @repo "erinversfeldcodes/gazebolang"
  @issue "repos/#{@repo}/issues/12"
  @pr_url "https://github.com/#{@repo}/pull/52"
  @pull "repos/#{@repo}/pulls/52"
  @sha "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"
  @runs "repos/#{@repo}/commits/#{@sha}/check-runs?per_page=100"
  @rules "repos/#{@repo}/rules/branches/main"
  @branch "heph/12-a-ticket"
  @earlier "2026-11-17T07:00:00Z"
  @approved_at "2026-11-18T07:00:00Z"

  setup do
    gh = StandInGitHub.install_for_test("resume")

    Application.put_env(:control_plane, :intake,
      gh: gh.gh,
      heph: gh.heph,
      repositories: [@repo]
    )

    Application.put_env(:control_plane, :settle, revisions: 2)

    # Ticket 12 was approved on the 17th and worked: its pull request exists. A maintainer
    # labels it ready again on the 18th, and nobody has edited it since.
    listed(gh, ["heph:ready", "heph:failed"])
    labelled(gh, [{"maint", @approved_at}])
    permission(gh, "maint", "write")
    permission(gh, "stranger", "read")
    edits(gh, [])
    StandInGitHub.heph_prints(gh, built("maint", @approved_at))
    pull(gh, %{})

    {:ok, original} = Workloads.create(workload_approved(@earlier))
    completed(original.id, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
    Workloads.settle(original.id)

    %{gh: gh, original: Workloads.get(original.id)}
  end

  # The ticket as the list of ready tickets shows it.
  defp listed(gh, labels) do
    StandInGitHub.respond(gh, ControlPlane.GitHub.Tracker.ready_endpoint(@repo, "heph:ready"), [
      %{
        "number" => 12,
        "state" => "open",
        "title" => "A ticket",
        "labels" => Enum.map(labels, &%{"name" => &1})
      }
    ])
  end

  defp labelled(gh, labellings) do
    events =
      for {login, at} <- labellings,
          do: %{
            "event" => "labeled",
            "created_at" => at,
            "actor" => %{"login" => login},
            "label" => %{"name" => "heph:ready"}
          }

    StandInGitHub.respond(gh, ControlPlane.GitHub.Tracker.events_endpoint(@repo, 12), events)
  end

  defp permission(gh, login, level),
    do:
      StandInGitHub.respond(gh, ControlPlane.GitHub.CodeHost.permission_endpoint(@repo, login), %{
        "permission" => level,
        "role_name" => level
      })

  defp edits(gh, edits) do
    nodes =
      for {login, at} <- edits, do: %{"editedAt" => at, "editor" => login && %{"login" => login}}

    StandInGitHub.respond_graphql(gh, 12, %{
      "data" => %{"repository" => %{"issue" => %{"userContentEdits" => %{"nodes" => nodes}}}}
    })
  end

  defp built(approver, at) do
    workload()
    |> put_in(["ticket", "number"], "12")
    |> put_in(["approval"], %{"approvedBy" => approver, "approvedAt" => at})
  end

  defp workload_approved(at) do
    workload()
    |> put_in(["ticket", "number"], "12")
    |> put_in(["approval"], %{"approvedBy" => "maint", "approvedAt" => at})
  end

  # The pull request as GitHub has it now.
  defp pull(gh, overrides) do
    StandInGitHub.respond(
      gh,
      @pull,
      Map.merge(
        %{
          "state" => "open",
          "merged" => false,
          "head" => %{"sha" => @sha, "ref" => @branch, "repo" => %{"full_name" => @repo}},
          "base" => %{"ref" => "main"}
        },
        overrides
      )
    )
  end

  defp completed(id, outcome, record) do
    {:ok, _} = Events.append(id, event(id, 1, started()))
    {:ok, _} = Events.append(id, event(id, 2, finished(outcome, "")))
    Workloads.keep_record(id, Map.put(record, "outcome", outcome))
  end

  # A revision of the workload, with this attempt, that ended as the outcome says.
  defp revision_of(parent, attempt, outcome, record) do
    workload =
      parent.workload
      |> Map.put("id", Ecto.UUID.generate())
      |> Map.put("revision", %{
        "pullRequestNumber" => "52",
        "pullRequestUrl" => @pr_url,
        "branch" => @branch,
        "attempt" => attempt,
        "failures" => [%{"name" => "ci", "result" => "failure", "excerpt" => "x"}]
      })

    {:ok, child} = Workloads.create(workload, parent: parent.id)
    completed(child.id, outcome, record)
    Workloads.settle(child.id)
    Workloads.get(child.id)
  end

  defp writes(gh), do: StandInGitHub.writes(gh)

  defp record_branch(workload, branch) do
    Workloads.keep_record(
      workload.id,
      Map.put(workload.record, "pullRequest", %{"url" => @pr_url, "headBranch" => branch})
    )
  end

  defp settled?(id), do: Workloads.get(id).settled_at != nil

  defp count_workloads, do: Repo.aggregate(ControlPlane.Workload, :count)

  test "a re-approved ticket with an open pull request resumes it and starts no workload", %{
    gh: gh,
    original: original
  } do
    before = count_workloads()

    assert [%{ticket: 12, result: :resumed}] = Run.run(@repo)

    assert count_workloads() == before
    assert all_enqueued(worker: RunWorkload) == []
    resumed = Workloads.get(original.id)
    refute resumed.settled_at, "it is looked at again"
    assert resumed.budget_base == 0
    assert DateTime.to_iso8601(resumed.resumed_for) =~ "2026-11-18T07:00:00"
    assert StandInGitHub.writes(gh) != []
  end

  test "the labels end as running, and only the ones the ticket has are removed", %{gh: gh} do
    assert [%{result: :resumed}] = Run.run(@repo)

    posted = for {"POST", @issue <> "/labels", [field]} <- writes(gh), do: field
    removed = for {"DELETE", @issue <> "/labels/" <> label, _} <- writes(gh), do: label

    assert posted == ["labels[]=heph:running"]
    assert Enum.sort(removed) == ["heph%3Afailed", "heph%3Aready"]
  end

  test "a ticket with every state label has each removed", %{gh: gh} do
    listed(gh, ["heph:ready", "heph:failed", "heph:done", "heph:blocked", "bug"])

    assert [%{result: :resumed}] = Run.run(@repo)

    removed = for {"DELETE", @issue <> "/labels/" <> label, _} <- writes(gh), do: label

    assert Enum.sort(removed) ==
             ["heph%3Ablocked", "heph%3Adone", "heph%3Afailed", "heph%3Aready"]

    refute Enum.any?(removed, &(&1 =~ "bug"))
  end

  test "the ticket is told who resumed it and which pull request", %{gh: gh} do
    assert [%{result: :resumed}] = Run.run(@repo)

    assert [{"POST", @issue <> "/comments", ["body=" <> body]}] =
             Enum.filter(writes(gh), fn {m, e, _} ->
               m == "POST" and e == @issue <> "/comments"
             end)

    assert body =~ "resumed"
    assert body =~ "maint"
    assert body =~ @pr_url
  end

  test "an approval resumes once", %{original: original} do
    assert [%{result: :resumed}] = Run.run(@repo)
    Workloads.settle(original.id)

    assert [%{result: {:skipped, :already_started}}] = Run.run(@repo)
    assert settled?(original.id)
  end

  test "a ticket whose workload never opened a pull request starts a new one, as before", %{
    gh: gh,
    original: original
  } do
    # Forget the pull request: what is left is a workload that failed before one existed.
    Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^original.id),
      set: [record: %{"outcome" => "OUTCOME_FAILED"}, state: "failed"]
    )

    StandInGitHub.heph_prints(gh, built("maint", @approved_at))

    assert [%{result: :started}] = Run.run(@repo)
    assert [_] = all_enqueued(worker: RunWorkload)
  end

  test "a merged pull request is not resumed, and the ticket says why it is skipped", %{gh: gh} do
    pull(gh, %{"state" => "closed", "merged" => true})

    assert [%{result: {:skipped, :pull_request_merged}}] = Run.run(@repo)
    assert writes(gh) == []
  end

  describe "re-approving a ticket whose pull request merged and that is still open" do
    @skill "repos/erinversfeldcodes/athenaeum/contents/skills/ticket-completeness/SKILL.md?ref=v0.26.0"

    setup %{gh: gh} do
      Application.put_env(:control_plane, :settle,
        revisions: 2,
        completeness: [@repo],
        athenaeum_ref: "v0.26.0"
      )

      pull(gh, %{"state" => "closed", "merged" => true})
      StandInGitHub.respond(gh, @issue, %{"number" => 12, "state" => "open"})
      StandInGitHub.respond_text(gh, @skill, "the skill")
      :ok
    end

    defp evaluations(original),
      do:
        Enum.filter(
          Workloads.for_ticket(@repo, 12),
          &(&1.id != original.id and is_map(&1.workload["completeness"]))
        )

    test "asks for a judgement of whether its goal is met", %{original: original} do
      assert [%{result: {:evaluating, id}}] = Run.run(@repo)

      assert [evaluation] = evaluations(original)
      assert evaluation.id == id
      assert evaluation.state == "queued"
      assert evaluation.workload["completeness"]["skillDocument"] == "the skill"
      assert_enqueued(worker: RunWorkload, args: %{"workload_id" => id})
    end

    test "the judgement is built for the re-approval, so that the approval is seen as acted on",
         %{
           gh: gh
         } do
      assert [%{result: {:evaluating, _}}] = Run.run(@repo)

      # The ticket's first approval was on the 17th; this one, on the 18th, is the one that
      # asked for the judgement. The workload carries the one that asked, or the next pass
      # does not know it was acted on, and asks again, for as long as the label stands.
      assert List.last(StandInGitHub.heph_calls(gh)) ==
               "workload 12 --repo #{@repo} --approver maint --approved-at #{@approved_at} --timeout-seconds 3600"
    end

    test "one approval asks for one judgement", %{original: original} do
      assert [%{result: {:evaluating, _}}] = Run.run(@repo)
      assert [%{result: {:skipped, _}}] = Run.run(@repo)

      assert length(evaluations(original)) == 1
    end

    test "a ticket the merge closed is not judged", %{gh: gh, original: original} do
      StandInGitHub.respond(gh, @issue, %{"number" => 12, "state" => "closed"})

      assert [%{result: {:skipped, :ticket_closed}}] = Run.run(@repo)
      assert evaluations(original) == []
    end

    test "a repository that has not opted in is left as before", %{original: original} do
      Application.put_env(:control_plane, :settle, revisions: 2)

      assert [%{result: {:skipped, :pull_request_merged}}] = Run.run(@repo)
      assert evaluations(original) == []
    end

    test "a pull request closed without merging is still not judged", %{
      gh: gh,
      original: original
    } do
      pull(gh, %{"state" => "closed", "merged" => false})

      assert [%{result: {:skipped, :pull_request_closed}}] = Run.run(@repo)
      assert evaluations(original) == []
    end
  end

  test "a pull request closed without merging is not resumed either", %{gh: gh} do
    pull(gh, %{"state" => "closed", "merged" => false})

    assert [%{result: {:skipped, :pull_request_closed}}] = Run.run(@repo)
    assert writes(gh) == []
  end

  test "a pull request that is not a branch the runtime made is not resumed", %{gh: gh} do
    pull(gh, %{
      "head" => %{"sha" => @sha, "ref" => "feature/theirs", "repo" => %{"full_name" => @repo}}
    })

    assert [%{result: {:skipped, :not_a_runtime_pull_request}}] = Run.run(@repo)
  end

  test "a pull request whose head is the recorded branch is resumed, whatever the branch is called",
       %{gh: gh, original: original} do
    record_branch(original, "feature/PROJ-12-a-ticket")

    pull(gh, %{
      "head" => %{
        "sha" => @sha,
        "ref" => "feature/PROJ-12-a-ticket",
        "repo" => %{"full_name" => @repo}
      }
    })

    assert [%{result: :resumed}] = Run.run(@repo)
  end

  test "a pull request with the old prefix but another recorded branch is not resumed", %{
    gh: gh,
    original: original
  } do
    record_branch(original, "feature/PROJ-12-a-ticket")

    assert [%{result: {:skipped, :not_a_runtime_pull_request}}] = Run.run(@repo)
    assert writes(gh) == []
  end

  test "a pull request from another repository is not resumed", %{gh: gh} do
    pull(gh, %{
      "head" => %{"sha" => @sha, "ref" => @branch, "repo" => %{"full_name" => "someone/fork"}}
    })

    assert [%{result: {:skipped, :not_a_runtime_pull_request}}] = Run.run(@repo)
  end

  test "a pull request GitHub cannot be asked about is not resumed", %{gh: gh} do
    StandInGitHub.fail(gh, @pull, "gh: HTTP 502")

    assert [%{result: {:skipped, {:github_error, message}}}] = Run.run(@repo)
    assert message =~ "502"
  end

  test "a re-approval by someone who cannot write resumes nothing", %{gh: gh, original: original} do
    labelled(gh, [{"stranger", @approved_at}])

    assert [%{result: {:skipped, :approver_cannot_write}}] = Run.run(@repo)
    assert settled?(original.id)
    assert writes(gh) == []
  end

  test "an edit by someone who cannot write after the approval resumes nothing", %{
    gh: gh,
    original: original
  } do
    edits(gh, [{"stranger", "2026-11-18T08:00:00Z"}])

    assert [%{result: {:skipped, :edited_after_approval}}] = Run.run(@repo)
    assert settled?(original.id)
  end

  test "the workload resumed is the latest one that completed with the pull request", %{
    original: original
  } do
    revision =
      revision_of(original, 1, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})

    # A later revision that changed nothing has no pull request in its record.
    failed = revision_of(revision, 2, "OUTCOME_FAILED", %{})

    assert [%{result: :resumed}] = Run.run(@repo)

    refute settled?(revision.id)
    assert settled?(original.id)
    assert settled?(failed.id)
    assert Workloads.get(revision.id).budget_base == 1
  end

  test "a review of the pull request is not what is resumed, however late it ended", %{
    original: original
  } do
    review =
      original.workload
      |> Map.put("id", Ecto.UUID.generate())
      |> Map.put("review", %{
        "pullRequestNumber" => "52",
        "pullRequestUrl" => @pr_url,
        "lens" => "rust",
        "lensDocument" => "x"
      })

    {:ok, record} = Workloads.create(review, parent: original.id)
    completed(record.id, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
    Workloads.settle(record.id)

    Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^record.id),
      set: [inserted_at: DateTime.add(DateTime.utc_now(), 3600, :second)]
    )

    assert [%{result: :resumed}] = Run.run(@repo)

    refute settled?(original.id)
    assert settled?(record.id)
  end

  test "a workload that did not complete is not what is resumed, even with a pull request", %{
    original: original
  } do
    # A revision that pushed and then failed to end well: its record names the pull request.
    failed =
      revision_of(original, 2, "OUTCOME_FAILED", %{"pullRequest" => %{"url" => @pr_url}})

    Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^failed.id),
      set: [state: "failed"]
    )

    assert [%{result: :resumed}] = Run.run(@repo)

    refute settled?(original.id)
    assert settled?(failed.id)
    assert Workloads.get(original.id).budget_base == 0
  end

  describe "settling what was resumed" do
    defp run(id, name, conclusion),
      do: %{"id" => id, "name" => name, "status" => "completed", "conclusion" => conclusion}

    defp checks(gh, runs) do
      StandInGitHub.respond(gh, @rules, [
        %{
          "type" => "required_status_checks",
          "parameters" => %{"required_status_checks" => [%{"context" => "ci"}]}
        }
      ])

      StandInGitHub.respond(gh, @runs, %{"total_count" => length(runs), "check_runs" => runs})
    end

    defp result(id), do: Enum.find(Settle.run(), &(&1.workload_id == id)).result

    test "green checks settle it done again, and no workload is started", %{
      gh: gh,
      original: original
    } do
      checks(gh, [run(1, "ci", "success")])
      assert [%{result: :resumed}] = Run.run(@repo)

      assert result(original.id) == :done

      assert settled?(original.id)
      assert all_enqueued(worker: RunWorkload) == []
      posted = for {"POST", @issue <> "/labels", [field]} <- writes(gh), do: field
      assert "labels[]=heph:done" in posted
    end

    test "a failing check starts a revision, with a budget counted from the resume", %{
      gh: gh,
      original: original
    } do
      # The pull request used its revisions: this is attempt 2 of 2 and it still fails.
      revision =
        revision_of(original, 2, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})

      checks(gh, [run(1, "ci", "failure")])
      StandInGitHub.respond_text(gh, "repos/#{@repo}/actions/jobs/1/logs", "FAILED\n")
      assert [%{result: :resumed}] = Run.run(@repo)

      # Without the resume this would fail the ticket for want of revisions.
      assert result(revision.id) == {:revising, 3}

      next = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == revision.id))
      assert next.workload["revision"]["attempt"] == 3
      assert next.budget_base == 2, "the new revision inherits where the budget started"

      assert Enum.any?(writes(gh), fn
               {"POST", @issue <> "/comments", ["body=" <> text]} ->
                 text =~ "revision 1 of 2"

               _ ->
                 false
             end)
    end

    test "edit, re-approve, resume: the revision carries the ticket as it reads now", %{
      gh: gh,
      original: original
    } do
      edited =
        built("maint", @approved_at)
        |> put_in(["ticket", "title"], "A rewritten title")
        |> put_in(["ticket", "body"], "The rewritten body.")

      StandInGitHub.heph_prints(gh, edited)
      checks(gh, [run(1, "ci", "failure")])
      StandInGitHub.respond_text(gh, "repos/#{@repo}/actions/jobs/1/logs", "FAILED\n")

      assert [%{result: :resumed}] = Run.run(@repo)
      assert result(original.id) == {:revising, 1}

      next = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == original.id))
      assert next.workload["ticket"]["body"] == "The rewritten body."
      assert next.workload["ticket"]["title"] == "A rewritten title"
    end

    test "the resumed workload, which later reviews are built from, holds the ticket as it reads now",
         %{
           gh: gh,
           original: original
         } do
      StandInGitHub.heph_prints(
        gh,
        put_in(built("maint", @approved_at), ["ticket", "body"], "The rewritten body.")
      )

      assert [%{result: :resumed}] = Run.run(@repo)

      assert Workloads.get(original.id).workload["ticket"]["body"] == "The rewritten body."
    end

    test "a ticket that cannot be read at a resume is not resumed on the old text", %{
      gh: gh,
      original: original
    } do
      StandInGitHub.heph_fails(gh, "GitHub is down")

      assert [%{result: {:skipped, {:could_not_build, message}}}] = Run.run(@repo)
      assert message =~ "GitHub is down"
      assert settled?(original.id), "it is left for the next pass"
      assert Workloads.get(original.id).resumed_for == nil
    end

    # The revision pushed, so the head it settles on is not the commit it began from.
    defp pushed(revision) do
      ControlPlane.Repo.update_all(
        Ecto.Query.from(w in ControlPlane.Workload, where: w.id == ^revision.id),
        set: [workload: put_in(revision.workload, ["repository", "baseCommit"], "0ldc0mm1t")]
      )
    end

    test "an edit without a re-approval is not used by the revision, and the ticket is told once",
         %{gh: gh, original: original} do
      checks(gh, [run(1, "ci", "failure")])
      StandInGitHub.respond_text(gh, "repos/#{@repo}/actions/jobs/1/logs", "FAILED\n")
      assert [%{result: :resumed}] = Run.run(@repo)

      # A maintainer edits the ticket after the resume read it, and does not approve again.
      edited_at = DateTime.utc_now() |> DateTime.add(60, :second) |> DateTime.to_iso8601()
      edits(gh, [{"maint", edited_at}])

      assert result(original.id) == {:revising, 1}

      first = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == original.id))
      assert first.workload["ticket"] == Workloads.get(original.id).workload["ticket"]

      told = fn ->
        for {"POST", @issue <> "/comments", ["body=" <> body]} <- writes(gh),
            body =~ "edited",
            do: body
      end

      assert [_] = told.()

      # The next revision, for the same edit, says nothing more. The check fails another way
      # this time, so it is revised and not held as the same error.
      StandInGitHub.respond_text(gh, "repos/#{@repo}/actions/jobs/1/logs", "FAILED: login\n")
      pushed(first)
      completed(first.id, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
      assert result(first.id) == {:revising, 2}
      assert [_] = told.()
    end

    test "the budget given by a resume runs out like any other", %{gh: gh, original: original} do
      revision =
        revision_of(original, 2, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})

      checks(gh, [run(1, "ci", "failure")])
      StandInGitHub.respond_text(gh, "repos/#{@repo}/actions/jobs/1/logs", "FAILED\n")
      assert [%{result: :resumed}] = Run.run(@repo)
      assert result(revision.id) == {:revising, 3}

      # Revision 3 (the resume's first) pushes and fails again, then revision 4 does too,
      # each another way, so that it is the budget that stops them and not a repeated error.
      logs = "repos/#{@repo}/actions/jobs/1/logs"
      first = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == revision.id))
      pushed(first)
      completed(first.id, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
      StandInGitHub.respond_text(gh, logs, "FAILED: login\n")
      assert result(first.id) == {:revising, 4}

      second = Enum.find(Workloads.for_ticket(@repo, 12), &(&1.parent_id == first.id))
      pushed(second)
      completed(second.id, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
      StandInGitHub.respond_text(gh, logs, "FAILED: signup\n")

      assert {:failed, ["ci"], note} = result(second.id)
      assert note =~ "2 of 2"
    end
  end

  describe "a ticket whose branch is pushed and whose pull request was never opened" do
    @pushed_list "repos/#{@repo}/pulls?state=all&head=erinversfeldcodes:#{@branch}&sort=created&direction=desc&per_page=100"
    @pulls "repos/#{@repo}/pulls"

    # A later run than the original's pushed its branch and ended without a pull request.
    defp pushed_run(gh) do
      {:ok, run} = Workloads.create(workload_approved(@earlier))

      completed(run.id, "OUTCOME_FAILED", %{
        "pushedBranch" => %{"branch" => @branch, "title" => "feat: a thing", "body" => "why"}
      })

      Workloads.settle(run.id)
      StandInGitHub.respond(gh, @pushed_list, [])

      StandInGitHub.respond_write(gh, "POST", @pulls, %{
        "html_url" => "https://github.com/#{@repo}/pull/61",
        "number" => 61
      })

      run
    end

    defp opened(gh), do: Enum.filter(StandInGitHub.writes(gh), &(elem(&1, 1) == @pulls))

    test "re-approving it opens the pull request, and runs no agent", %{gh: gh} do
      run = pushed_run(gh)
      before = length(Workloads.for_ticket(@repo, 12))

      assert [%{ticket: 12, result: :resumed}] = Run.run(@repo)

      assert [{"POST", @pulls, sent}] = opened(gh)
      assert "head=#{@branch}" in sent

      assert %{state: "completed", record: %{"pullRequest" => %{"url" => url}}} =
               Workloads.get(run.id)

      assert url =~ "pull/61"
      assert length(Workloads.for_ticket(@repo, 12)) == before, "no new workload"
      assert StandInGitHub.heph_calls(gh) == []
    end

    test "a second pass opens nothing more", %{gh: gh} do
      pushed_run(gh)

      Run.run(@repo)
      Run.run(@repo)

      assert [_] = opened(gh)
    end

    test "a pull request already open for the branch is taken, not a second made", %{gh: gh} do
      run = pushed_run(gh)

      StandInGitHub.respond(gh, @pushed_list, [
        %{"html_url" => "https://github.com/#{@repo}/pull/60", "number" => 60}
      ])

      assert [%{result: :resumed}] = Run.run(@repo)

      assert opened(gh) == []
      assert Workloads.get(run.id).record["pullRequest"]["number"] == 60
    end

    test "when it still cannot be opened, the ticket is told and it is tried at later passes",
         %{gh: gh} do
      run = pushed_run(gh)
      StandInGitHub.fail_write(gh, "POST", @pulls, "gh: HTTP 502")

      assert [%{result: :resumed}] = Run.run(@repo)

      assert Workloads.get(run.id).state == "pushed"

      assert Enum.any?(StandInGitHub.writes(gh), fn {_, endpoint, fields} ->
               endpoint == @issue <> "/comments" and
                 Enum.any?(fields, &(&1 =~ "could not be opened"))
             end)
    end
  end

  describe "a resume with webhooks on" do
    setup do
      Application.put_env(:control_plane, :webhooks, secret_file: "/nonexistent")
      on_exit(fn -> Application.delete_env(:control_plane, :webhooks) end)
    end

    test "is looked at without waiting for the hour", %{original: original} do
      assert [%{result: :resumed}] = Run.run(@repo)

      assert [%{args: %{"workload_id" => id}}] =
               all_enqueued(worker: ControlPlane.Jobs.SettleWorkload)

      assert id == original.id
    end
  end

  describe "starting a ticket again from the current base" do
    @restart_labelled "2026-11-18T07:00:00Z"
    @close "repos/#{@repo}/pulls/52"

    setup %{gh: gh} do
      listed(gh, ["heph:restart", "heph:failed"])

      StandInGitHub.respond(
        gh,
        ControlPlane.GitHub.Tracker.ready_endpoint(@repo, "heph:ready"),
        []
      )

      StandInGitHub.respond(
        gh,
        ControlPlane.GitHub.Tracker.ready_endpoint(@repo, "heph:restart"),
        [
          %{
            "number" => 12,
            "state" => "open",
            "title" => "A ticket",
            "labels" => [%{"name" => "heph:restart"}, %{"name" => "heph:failed"}]
          }
        ]
      )

      StandInGitHub.respond(gh, ControlPlane.GitHub.Tracker.events_endpoint(@repo, 12), [
        %{
          "event" => "labeled",
          "created_at" => @restart_labelled,
          "actor" => %{"login" => "maint"},
          "label" => %{"name" => "heph:restart"}
        }
      ])

      :ok
    end

    defp closes(gh),
      do: for({"PATCH", @close, fields} <- StandInGitHub.writes(gh), do: fields)

    defp new_runs do
      for w <- Workloads.for_ticket(@repo, 12), w.state == "queued", do: w
    end

    test "closes the old pull request once, saying why, and queues one implementation",
         %{gh: gh, original: original} do
      assert [%{ticket: 12, result: :started}] = Run.run(@repo)

      assert closes(gh) == [["state=closed"]]

      assert Enum.any?(StandInGitHub.writes(gh), fn
               {"POST", "repos/#{@repo}/issues/52/comments", [body]} ->
                 body =~ "started again from the current base" and body =~ "maint"

               _ ->
                 false
             end)

      assert [run] = new_runs()
      assert run.id != original.id
      assert run.workload["restart"] == 1
      refute run.workload["revision"]

      assert Enum.any?(StandInGitHub.writes(gh), fn
               {"DELETE", "repos/#{@repo}/issues/12/labels/heph%3Arestart", _} -> true
               _ -> false
             end)

      # The label may still be listed by a pass that began before it came off.
      Run.run(@repo)
      assert closes(gh) == [["state=closed"]]
      assert length(new_runs()) == 1
    end

    test "a closed pull request does not stop the ticket being run", %{gh: gh} do
      pull(gh, %{"state" => "closed"})

      assert [%{ticket: 12, result: :started}] = Run.run(@repo)

      assert closes(gh) == [], "it is closed already"
      assert [%{workload: %{"restart" => 1}}] = new_runs()
    end

    defp ended(run, outcome, record) do
      completed(run.id, outcome, record)
      Workloads.settle(run.id)
    end

    test "the restarted run's pull request is the one looked at, however often the old one was revised",
         %{gh: gh, original: original} do
      revision_of(original, 2, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
      assert [%{result: :started}] = Run.run(@repo)
      assert [run] = new_runs()
      url = "https://github.com/#{@repo}/pull/60"
      ended(run, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => url, "number" => "60"}})

      assert Workloads.pull_request_workload(@repo, 12).id == run.id

      # The change's own state is kept as the code host reports it; the ticket is pointed at the
      # restarted run's pull request, 60, and not at the one the old run opened.
      for {number, state} <- [{60, "open"}, {52, "closed"}] do
        ControlPlane.Repo.insert!(%ControlPlane.PullRequest{
          repository: @repo,
          number: number,
          url: "https://github.com/#{@repo}/pull/#{number}",
          state: state,
          checks: "passing",
          changed_at: DateTime.utc_now(),
          refreshed_at: DateTime.utc_now()
        })
      end

      assert %{{@repo, 12} => %{url: ^url, state: "open"}} =
               ControlPlane.PullRequests.for_tickets([{@repo, 12}])

      assert closes(gh) == [["state=closed"]]
    end

    test "a restarted run that opened none leaves no pull request to hold the ticket back",
         %{original: original} do
      revision_of(original, 2, "OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
      assert [%{result: :started}] = Run.run(@repo)
      assert [run] = new_runs()
      ended(run, "OUTCOME_FAILED", %{})

      assert Workloads.pull_request_workload(@repo, 12) == nil
      assert ControlPlane.PullRequests.for_tickets([{@repo, 12}]) == %{}
    end

    test "a later run of a restarted ticket works on the restarted branch", %{gh: gh} do
      assert [%{result: :started}] = Run.run(@repo)
      assert [run] = new_runs()
      ended(run, "OUTCOME_FAILED", %{})

      # Approved again, as a person does after a failure, with the restart label gone.
      # `heph` builds each approval its own workload.
      StandInGitHub.heph_prints(
        gh,
        Map.put(built("maint", "2026-11-19T07:00:00Z"), "id", Ecto.UUID.generate())
      )

      StandInGitHub.respond(
        gh,
        ControlPlane.GitHub.Tracker.ready_endpoint(@repo, "heph:restart"),
        []
      )

      listed(gh, ["heph:ready", "heph:failed"])

      StandInGitHub.respond(gh, ControlPlane.GitHub.Tracker.events_endpoint(@repo, 12), [
        %{
          "event" => "labeled",
          "created_at" => "2026-11-19T07:00:00Z",
          "actor" => %{"login" => "maint"},
          "label" => %{"name" => "heph:ready"}
        }
      ])

      assert [%{result: :started}] = Run.run(@repo)
      assert [%{workload: %{"restart" => 1}}] = new_runs()
    end

    test "asked by someone who cannot write, nothing is closed or run", %{gh: gh} do
      StandInGitHub.respond(gh, ControlPlane.GitHub.Tracker.events_endpoint(@repo, 12), [
        %{
          "event" => "labeled",
          "created_at" => @restart_labelled,
          "actor" => %{"login" => "stranger"},
          "label" => %{"name" => "heph:restart"}
        }
      ])

      assert [%{result: {:skipped, :approver_cannot_write}}] = Run.run(@repo)
      assert closes(gh) == []
      assert new_runs() == []
    end
  end
end
