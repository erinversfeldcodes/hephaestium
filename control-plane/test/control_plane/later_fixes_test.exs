defmodule ControlPlane.LaterFixesTest do
  @moduledoc """
  What happened to a change after the run that delivered it is found in the default branch's
  commits and in the bug tickets, linked to the run through the pull request the run opened,
  and counted for the comparison of outcomes. The code host is the GitHub implementation with
  a recorded `gh`, so these show the logic against GitHub's shapes, not against GitHub.
  """

  use ControlPlane.DataCase

  import Ecto.Query

  alias ControlPlane.{Fixtures, LaterFix, LaterFixes, Repo, Schedule, StandInGitHub, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @now ~U[2026-12-05 12:00:00Z]
  @commits "repos/#{@repo}/commits?since=2026-10-21T12:00:00Z&per_page=100"
  @bugs "repos/#{@repo}/issues?labels=bug&state=all&since=2026-10-21T12:00:00Z&per_page=100"

  @sha52 String.duplicate("5", 40)
  @sha70 String.duplicate("7", 40)

  setup do
    gh = StandInGitHub.install_for_test("later-fixes")
    Application.put_env(:control_plane, :settle, completeness: [@repo])

    # Three runs, each of which opened a pull request: 52 for ticket 12, 60 for ticket 13,
    # 70 for ticket 14.
    runs = for {ticket, pull} <- [{12, 52}, {13, 60}, {14, 70}], do: delivered(ticket, pull)
    [a, b, c] = runs

    StandInGitHub.respond(gh, @commits, commits())
    StandInGitHub.respond(gh, @bugs, bugs())
    %{gh: gh, a: a, b: b, c: c}
  end

  defp delivered(ticket, pull) do
    workload = put_in(Fixtures.workload(), ["ticket", "number"], Integer.to_string(ticket))
    {:ok, created} = Workloads.create(workload)

    Workloads.keep_record(created.id, %{
      "pullRequest" => %{"url" => "https://github.com/#{@repo}/pull/#{pull}"}
    })

    created.id
  end

  defp commit(sha, message, at, login \\ "octocat", type \\ "User") do
    %{
      "sha" => sha,
      "commit" => %{"message" => message, "committer" => %{"date" => at}},
      "author" => %{"login" => login, "type" => type},
      "parents" => []
    }
  end

  defp sha(n), do: String.duplicate(Integer.to_string(n), 40)

  # Newest first, as GitHub lists them.
  defp commits do
    [
      commit(
        sha(1),
        ~s|Revert "Add parser (#52)"\n\nThis reverts commit #{@sha52}.|,
        "2026-12-04T09:00:00Z"
      ),
      commit(sha(2), "Fix the parser off by one, fixes #52", "2026-12-03T09:00:00Z"),
      commit(
        sha(3),
        "Tidy the parser, follow-up to #52",
        "2026-12-03T10:00:00Z",
        "dependabot[bot]",
        "Bot"
      ),
      commit(sha(4), ~s|Revert "Revert "Add parser (#52)""|, "2026-12-03T11:00:00Z"),
      commit(sha(5), "Correct an edge case, fixes #70 (#81)", "2026-12-04T10:00:00Z"),
      commit(sha(6), ~s|Revert "Something that was not ours (#999)"|, "2026-12-04T11:00:00Z"),
      commit(
        sha(8),
        "Revert the widget\n\nThis reverts commit #{@sha70}.",
        "2026-12-02T09:00:00Z"
      ),
      commit(sha(9), "Add other thing (#60)\n\nfixes #52", "2026-12-01T09:00:00Z"),
      commit(@sha52, "Add parser (#52)", "2026-11-28T09:00:00Z"),
      commit(@sha70, "Add widget (#70)", "2026-11-01T09:00:00Z")
    ]
  end

  defp bug(number, body, at),
    do: %{"number" => number, "title" => "Something broke", "body" => body, "created_at" => at}

  defp bugs do
    [
      bug(90, "After #52 merged the parser drops the last line.", "2026-12-02T09:00:00Z"),
      # Made before the change it names was delivered: it cannot be a later bug.
      bug(91, "Planning for #60.", "2026-11-30T09:00:00Z"),
      bug(92, "Nothing here names a change.", "2026-12-02T09:00:00Z"),
      bug(93, "Both #52 and #70 look wrong.", "2026-12-03T09:00:00Z"),
      Map.put(bug(94, "Is #52 right?", "2026-12-03T09:00:00Z"), "pull_request", %{})
    ]
  end

  defp rows do
    Repo.all(from l in LaterFix, order_by: [l.kind, l.ref])
    |> Enum.map(&{&1.kind, &1.ref, &1.delivered_pull_request, &1.workload_id})
  end

  test "reverts, bug tickets and a person's fixes are linked to the run that delivered the change",
       %{a: a, c: c} do
    LaterFixes.detect([@repo], @now)

    assert rows() ==
             Enum.sort([
               {"revert", sha(1), 52, a},
               {"revert", sha(8), 70, c},
               {"person_fix", sha(2), 52, a},
               {"follow_up_ticket", "90", 52, a},
               {"follow_up_ticket", "93", 52, a}
             ])
  end

  test "the same commits and tickets read again are the same rows", %{a: a} do
    LaterFixes.detect([@repo], @now)
    first = Repo.all(from l in LaterFix, select: {l.ref, l.detected_at})
    LaterFixes.detect([@repo], DateTime.add(@now, 3600, :second))

    assert Repo.aggregate(LaterFix, :count) == 5

    assert Repo.all(from l in LaterFix, select: {l.ref, l.detected_at}) |> Enum.sort() ==
             Enum.sort(first)

    assert LaterFixes.counts_for([a])[a] == %{revert: 1, follow_up_ticket: 2, person_fix: 1}
  end

  test "a run nothing came after has zeros, and a run asked about that does not exist has them too",
       %{a: a, b: b, c: c} do
    LaterFixes.detect([@repo], @now)
    nobody = Ecto.UUID.generate()

    assert LaterFixes.counts_for([a, b, c, nobody]) == %{
             a => %{revert: 1, follow_up_ticket: 2, person_fix: 1},
             b => %{revert: 0, follow_up_ticket: 0, person_fix: 0},
             c => %{revert: 1, follow_up_ticket: 0, person_fix: 0},
             nobody => %{revert: 0, follow_up_ticket: 0, person_fix: 0}
           }

    assert LaterFixes.counts_for([]) == %{}
  end

  test "a fix outside the window after the merge is not counted, and one inside is",
       %{a: a, c: c} do
    LaterFixes.detect([@repo], @now)

    refs =
      Repo.all(from l in LaterFix, where: l.kind == "person_fix", select: {l.ref, l.workload_id})

    assert refs == [{sha(2), a}]
    refute Enum.any?(refs, fn {_, id} -> id == c end)
  end

  test "a commit that delivers a run's own pull request is the agent's, not a person's fix" do
    LaterFixes.detect([@repo], @now)

    refute Repo.exists?(from l in LaterFix, where: l.ref == ^sha(9))
  end

  test "a bot's commit, a revert of a revert and a revert of what no run delivered are not counted" do
    LaterFixes.detect([@repo], @now)

    for n <- [3, 4, 6], do: refute(Repo.exists?(from l in LaterFix, where: l.ref == ^sha(n)))
  end

  test "a bug ticket is no later bug when it names no delivered change or was made before it" do
    LaterFixes.detect([@repo], @now)

    for number <- ["91", "92", "94"],
        do: refute(Repo.exists?(from l in LaterFix, where: l.ref == ^number))
  end

  test "a repository that has not opted in is not read", %{gh: gh} do
    Application.put_env(:control_plane, :settle, completeness: [])

    assert :ok =
             ControlPlane.Jobs.FindLaterFixes.perform(%Oban.Job{
               args: %{"now" => DateTime.to_iso8601(@now)}
             })

    assert Repo.aggregate(LaterFix, :count) == 0
    assert StandInGitHub.gh_calls(gh) == [], "nothing was asked of the code host"
  end

  test "a ticket number that is also another run's pull request number does not take its place",
       %{gh: gh, a: a} do
    # Ticket 52's run opened pull request 99; ticket 12's run opened pull request 52. The earlier
    # run is read first, and the revert of pull request 52 is still of the run that opened it.
    other = delivered(52, 99)

    Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^other),
      set: [inserted_at: ~U[2026-01-01 00:00:00.000000Z]]
    )

    StandInGitHub.respond(gh, @commits, [
      commit(
        sha(1),
        ~s|Revert "Add parser (#52)"\n\nThis reverts commit #{@sha52}.|,
        "2026-12-04T09:00:00Z"
      ),
      commit(@sha52, "Add parser (#52)", "2026-11-28T09:00:00Z")
    ])

    StandInGitHub.respond(gh, @bugs, [])
    LaterFixes.detect([@repo], @now)

    assert rows() == [{"revert", sha(1), 52, a}]
  end

  describe "the window after a merge in which a person's commit is a fix" do
    # Pull request 52 merged at 2026-11-28T09:00:00Z.
    defp fixes_made_at(gh, at) do
      StandInGitHub.respond(gh, @commits, [
        commit(sha(11), "Mend the parser, fixes #52", at),
        commit(@sha52, "Add parser (#52)", "2026-11-28T09:00:00Z")
      ])

      StandInGitHub.respond(gh, @bugs, [])
      LaterFixes.detect([@repo], @now)
      Repo.aggregate(LaterFix, :count)
    end

    test "a commit in the instant of the merge is not a fix of it", %{gh: gh} do
      assert fixes_made_at(gh, "2026-11-28T09:00:00Z") == 0
    end

    test "a commit a second after the merge is a fix", %{gh: gh} do
      assert fixes_made_at(gh, "2026-11-28T09:00:01Z") == 1
    end

    test "a commit exactly the window after the merge is a fix", %{gh: gh} do
      assert LaterFixes.window_days() == 14
      assert fixes_made_at(gh, "2026-12-12T09:00:00Z") == 1
    end

    test "a commit a second past the window is not", %{gh: gh} do
      assert fixes_made_at(gh, "2026-12-12T09:00:01Z") == 0
    end
  end

  test "two runs that opened the same pull request are one delivery, the earlier standing", %{
    gh: gh,
    a: a
  } do
    delivered(12, 52)
    StandInGitHub.respond(gh, @bugs, [])
    LaterFixes.detect([@repo], @now)

    assert Repo.one(from l in LaterFix, where: l.ref == ^sha(1), select: l.workload_id) == a
  end

  test "a code host that cannot be read leaves what was found and says so", %{gh: gh} do
    LaterFixes.detect([@repo], @now)
    StandInGitHub.fail(gh, @commits, "gh: HTTP 502")

    assert [{@repo, {:error, "gh: HTTP 502"}}] = LaterFixes.detect([@repo], @now)
    assert Repo.aggregate(LaterFix, :count) == 5
  end

  test "it runs hourly whether or not webhooks are on" do
    for webhooks <- [true, false] do
      assert {_, ControlPlane.Jobs.FindLaterFixes} =
               Enum.find(
                 Schedule.crontab(webhooks),
                 &(elem(&1, 1) == ControlPlane.Jobs.FindLaterFixes)
               )
    end
  end

  test "the job reads the repositories that opted in" do
    assert :ok =
             ControlPlane.Jobs.FindLaterFixes.perform(%Oban.Job{
               args: %{"now" => DateTime.to_iso8601(@now)}
             })

    assert Repo.aggregate(LaterFix, :count) == 5
  end

  test "the job performed again, as Oban does after a failure, leaves the same rows" do
    job = %Oban.Job{args: %{"now" => DateTime.to_iso8601(@now)}}

    assert :ok = ControlPlane.Jobs.FindLaterFixes.perform(job)

    first =
      Repo.all(
        from f in LaterFix, order_by: [f.kind, f.ref], select: {f.kind, f.ref, f.workload_id}
      )

    assert :ok = ControlPlane.Jobs.FindLaterFixes.perform(job)

    second =
      Repo.all(
        from f in LaterFix, order_by: [f.kind, f.ref], select: {f.kind, f.ref, f.workload_id}
      )

    assert length(first) == 5
    assert second == first
  end
end
